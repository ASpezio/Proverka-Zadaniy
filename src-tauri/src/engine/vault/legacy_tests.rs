//! Golden fixture was created with a separate implementation (OpenSSL via Python).
//! All keys, codes and file contents below are synthetic.
use super::*;

#[test]
fn existing_profile_and_portable_package_do_not_need_conversion() {
    let dir = std::env::temp_dir().join(format!("pz-vault-interop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let meta = r#"{"v":1,"mode":"account","check":"50565831000000000000000000000001192e13af5478d31b0012164ad07f761fe93af399ae4ea7406355be37c2bc","pw":{"salt":"000102030405060708090a0b0c0d0e0f","iter":150000,"check":"505658310000000000000000000000026d0a8fa64f8ce35a928682a63c7d6419a5c0a6ab106b2dfa37efe959ce4a","sealed":"505658310000000000000000000000037f6354b5c79a0344e77f65065a425a43cbd69378ba83f82b12259784829cdbc374b792008c1600e59d508216f0a0414a"}}"#;
    let pathname = dir.join("journal.json");
    std::fs::write(meta_path(&dir), meta).unwrap();
    let raw = unhex("505658310000000000000000000000040765c8651ee29f49e9778c597c2cf3301e11eaef83927395a55c3df36384");
    std::fs::write(&pathname, &raw).unwrap();
    init_slot(&dir);
    assert!(is_locked_in(&dir));
    unlock_password_in(&dir, "test legacy password", "").unwrap();
    assert_eq!(read(&pathname).unwrap(), b"legacy-journal");
    assert_eq!(std::fs::read(&pathname).unwrap(), raw);
    assert_eq!(std::fs::read_to_string(meta_path(&dir)).unwrap(), meta);
    let sibling = dir.join("session.json");
    write(&sibling, b"new work in legacy profile").unwrap();
    assert!(std::fs::read(&sibling).unwrap().starts_with(b"PVX1"));
    let pack=unhex("50565031000102030405060708090a0b0c0d0e0f000102030405060708090a0b2fd39adb4643c986f964e6479878cb15bd192d79b5eeb21436fdc418798db6");
    assert_eq!(open_pack("demo-code", &pack).unwrap(), b"legacy-transfer");
    assert!(open_pack("no", &pack).is_err());
    let mut broken = pack;
    *broken.last_mut().unwrap() ^= 1;
    assert!(open_pack("demo-code", &broken).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn no_cross_version_fallback_and_argon_profile_is_fixed() {
    let key = [49u8; 32];
    let mut data = seal_for_version(true, &key, b"synthetic").unwrap();
    assert!(data.starts_with(b"PVX2"));
    assert_eq!(open_with(&key, &data).unwrap(), b"synthetic");
    data[3] = b'1';
    assert!(open_with(&key, &data).is_none());
    assert!(pw_key("unknown", "fixture", &[0; 16], 150000).is_err());
    assert!(pw_key(PBKDF, "fixture", &[0; 16], u32::MAX).is_err());
    assert!(pw_key(ARGON, "fixture", &[0; 8], 2).is_err());
}

#[test]
fn missing_metadata_does_not_accept_an_arbitrary_code() {
    let dir = std::env::temp_dir().join(format!("pz-verified-recovery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let k = [57; 32];
    let p = dir.join("journal.json");
    let raw = seal_for_version(true, &k, b"teacher fixture").unwrap();
    std::fs::write(&p, &raw).unwrap();
    init_slot(&dir);
    assert!(unlock_in(&dir, &crypto::to_code(&[42; 32]), "").is_err());
    assert!(!meta_path(&dir).exists());
    assert_eq!(std::fs::read(&p).unwrap(), raw);
    std::fs::write(meta_path(&dir), "{").unwrap();
    assert!(unlock_in(&dir, &crypto::to_code(&k), "").is_err());
    assert_eq!(std::fs::read(meta_path(&dir)).unwrap(), b"{");
    std::fs::remove_file(meta_path(&dir)).unwrap();
    unlock_in(&dir, &crypto::to_code(&k), "").unwrap();
    assert_eq!(read(&p).unwrap(), b"teacher fixture");
    assert_eq!(std::fs::read(&p).unwrap(), raw);
    assert!(meta_in(&dir).v2);
    std::fs::remove_dir_all(&dir).unwrap();
}
