fn safety_api(c: &Arc<Core>, method: &str, payload: &Json) -> Result<Json, String> {
    super::super::api::dispatch(c, method, &payload.to_string()).and_then(|s| json::parse(&s))
}

struct Interrupted {
    calls: AtomicUsize,
    break_at: usize,
}

impl HttpClient for Interrupted {
    fn request(&self, _: &str, _: &str, _: &[(String,String)], _: Option<&str>, _: u64) -> Result<HttpResponse,String> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == self.break_at {
            return Err("таймаут подключения".into());
        }
        Ok(verdict())
    }
}

fn prepare_safety_fixture(c: &Core, review: bool) {
    {
        let mut ws = c.ws.lock().unwrap();
        for (i,w) in ws.works.iter_mut().enumerate() {
            w.group = "Группа 1".into();
            w.student = format!("Участник {}", i+1);
            w.semester = "2 семестр".into();
            w.free_note = Some("Проверить единицы измерения".into());
        }
    }
    {
        let mut st = c.settings.lock().unwrap();
        let p = st.get("providers").idx(0).clone().with("retries", 0);
        st.set("providers", vec![p]);
        st.set("journal_auto", true);
        if review {
            st.set("double_check", Json::obj().with("enabled",true).with("provider","fixture").with("model","review"));
        }
    }
    c.save_settings();
}

#[test]
fn disconnected_run_recovers_only_unfinished_work_after_reload() {
    let _vault = super::super::vault::TEST_VAULT_ROTATION.lock().unwrap_or_else(|e| e.into_inner());
    let model = Arc::new(Interrupted { calls: AtomicUsize::new(0), break_at: 1 });
    let (core, ids, rx) = fixture("recover-net", model.clone(), |_,_| {});
    prepare_safety_fixture(&core,false);
    let params = Json::obj().with("ids", ids).with("fresh", true);
    safety_api(&core,"start_check",&params).unwrap();
    let end = finished(&rx);
    assert_eq!(end.get("pause_reason").as_str(),Some("network"));
    assert_eq!(end.get("done").as_f64(),Some(1.0));
    assert!(end.get("paused").bool_or(false));
    assert!(core.journal.lock().unwrap().entries.is_empty());
    let before = core.state_json();
    let first_id = before.get("paused").idx(0).str_or("");
    core.reload_from_disk();
    let restored = core.state_json();
    assert_eq!(restored.get("paused").as_arr().len(),1);
    assert_ne!(restored.get("paused").idx(0).str_or(""),first_id);
    assert_eq!(restored.get("checkpoint").get("completed").as_f64(),Some(1.0));
    assert!(safety_api(&core,"start_check",&Json::obj()).is_err());
    let previous = core.settings().get("providers").clone();
    core.settings.lock().unwrap().set("providers",vec![previous.idx(0).clone().with("model","other")]);
    assert!(safety_api(&core,"resume_check",&Json::obj()).is_err());
    core.settings.lock().unwrap().set("providers",previous);
    core.ws.lock().unwrap().works[1].semester = "1 семестр".into();
    assert!(safety_api(&core,"resume_check",&Json::obj()).is_err());
    core.ws.lock().unwrap().works[1].semester = "2 семестр".into();
    let answer = safety_api(&core,"resume_check",&Json::obj()).unwrap();
    assert_eq!(answer.get("count").as_f64(),Some(1.0));
    assert!(core.no_cache.load(Ordering::SeqCst));
    assert!(finished(&rx).get("finished").bool_or(false));
    assert_eq!(model.calls.load(Ordering::SeqCst),3);
    assert_eq!(core.journal.lock().unwrap().entries.len(),2);
    core.reload_from_disk();
    assert_eq!(core.journal.lock().unwrap().entries.len(),2);
    assert!(core.state_json().get("checkpoint").is_null());
    assert!(safety_api(&core,"resume_check",&Json::obj()).is_err());
    std::fs::remove_dir_all(&core.data_dir).unwrap();
}

#[test]
fn reviewer_outage_does_not_commit_a_partial_grade() {
    let _vault = super::super::vault::TEST_VAULT_ROTATION.lock().unwrap_or_else(|e| e.into_inner());
    let model = Arc::new(Interrupted { calls: AtomicUsize::new(0), break_at: 1 });
    let (core,ids,rx) = fixture("recover-review", model.clone(), |_,_| {});
    prepare_safety_fixture(&core,true);
    core.ws.lock().unwrap().outcomes.insert(ids[0].clone(), Outcome { grade: Some(5.0), status: "done".into(), ..Outcome::default() });
    start(&core,vec![ids[0].clone()],true,false).unwrap();
    assert!(finished(&rx).get("paused").bool_or(false));
    assert_eq!(core.ws.lock().unwrap().outcomes[&ids[0]].grade,Some(5.0));
    assert!(core.journal.lock().unwrap().entries.is_empty());
    core.reload_from_disk();
    safety_api(&core,"resume_check",&Json::obj()).unwrap();
    assert!(finished(&rx).get("finished").bool_or(false));
    assert_eq!(model.calls.load(Ordering::SeqCst),3); // основная модель не вызывается повторно после сбоя проверяющей
    assert_eq!(core.journal.lock().unwrap().entries.len(),1);
    std::fs::remove_dir_all(&core.data_dir).unwrap();
}

#[test]
fn crash_snapshots_recover_before_and_after_final_journal_write() {
    use super::super::vault;
    let _vault = vault::TEST_VAULT_ROTATION.lock().unwrap_or_else(|e| e.into_inner());
    let model = Arc::new(Interrupted { calls: AtomicUsize::new(0), break_at: usize::MAX });
    let (tx, snapshots) = mpsc::channel();
    let path = Arc::new(Mutex::new(std::path::PathBuf::new()));
    let disk = path.clone();
    let (core, ids, rx) = fixture("recover-crash", model.clone(), move |event,payload| {
        if event == "run_state" && payload.get("running").bool_or(false) {
            tx.send(vault::read_to_string(disk.lock().unwrap().as_path()).unwrap()).unwrap();
        }
    });
    let session = core.data_dir.join("session.json");
    *path.lock().unwrap() = session.clone();
    prepare_safety_fixture(&core,false);
    start(&core,ids,true,false).unwrap();
    assert!(finished(&rx).get("finished").bool_or(false));
    let snapshots: Vec<String> = snapshots.try_iter().collect();
    let restore = |i: usize| {
        vault::write_sealed_atomic(&session,snapshots[i].as_bytes()).unwrap();
        core.reload_from_disk();
        core.state_json()
    };
    assert_eq!(restore(0).get("paused").as_arr().len(),2);
    assert_eq!(restore(1).get("paused").as_arr().len(),1);
    assert_eq!(restore(2).get("paused").as_arr().len(),0);
    // Журнал уже записан, но рабочая сессия всё ещё содержит точку восстановления.
    assert_eq!(core.journal.lock().unwrap().entries.len(),2);
    safety_api(&core,"finish_checkpoint",&Json::obj()).unwrap();
    assert!(safety_api(&core,"finish_checkpoint",&Json::obj()).is_err());
    assert_eq!(core.journal.lock().unwrap().entries.len(),2);
    assert_eq!(model.calls.load(Ordering::SeqCst),2);
    // Снимок после первого ответа, без готового журнала.
    core.journal.lock().unwrap().entries.clear();
    core.journal.lock().unwrap().save().unwrap();
    restore(1);
    safety_api(&core,"resume_check",&Json::obj()).unwrap();
    assert!(finished(&rx).get("finished").bool_or(false));
    assert_eq!(model.calls.load(Ordering::SeqCst),3);
    assert_eq!(core.journal.lock().unwrap().entries.len(),2);
    std::fs::remove_dir_all(&core.data_dir).unwrap();
}

#[test]
fn cancelled_check_is_not_recovered_even_if_app_quits_immediately() {
    let _vault = super::super::vault::TEST_VAULT_ROTATION.lock().unwrap_or_else(|e| e.into_inner());
    let (entered,wait) = mpsc::channel();
    let (release,blocker) = mpsc::channel();
    let model = Arc::new(BlockingModel { entered, release: Mutex::new(blocker), calls: AtomicUsize::new(0) });
    let (core,ids,rx) = fixture("recover-cancel",model, |_,_| {});
    let r = start(&core,ids,true,false).unwrap();
    wait.recv_timeout(Duration::from_secs(8)).unwrap();
    stop(&core,Some(r.get("run_id").i64_or(0) as u64),false).unwrap();
    let snap = super::super::vault::read_to_string(core.data_dir.join("session.json")).unwrap();
    assert!(json::parse(&snap).unwrap().get("checkpoint").is_null());
    assert!(finished(&rx).get("cancelled").bool_or(false));
    release.send(()).unwrap();
    core.reload_from_disk();
    assert!(safety_api(&core,"resume_check",&Json::obj()).is_err());
    std::fs::remove_dir_all(&core.data_dir).unwrap();
}

#[test]
fn mixed_route_preview_is_read_only_masks_metadata_and_rejects_stale_consent() {
    let _vault = super::super::vault::TEST_VAULT_ROTATION.lock().unwrap_or_else(|e| e.into_inner());
    let model = Arc::new(Interrupted { calls: AtomicUsize::new(0), break_at: usize::MAX });
    let (core,ids,_) = fixture("check-privacy",model.clone(), |_,_| {});
    let params = Json::obj().with("action","start_check").with("ids",vec![ids[0].clone()]);
    let a = Json::obj().with("kind","ollama").with("id","fixture").with("model","qwen");
    let b = Json::obj().with("kind","openai").with("id","public").with("api_key","secret-key")
        .with("base_url","https://example.test/secret-path?token=hidden").with("model","reviewer");
    {
        let mut ws = core.ws.lock().unwrap();
        let w = &mut ws.works[0];
        w.student = "Антонов Аркадий".into();
        w.name = "Антонов_ПР1.txt".into();
        w.group = "test@example.org".into();
        w.sources.push(core.data_dir.join("Отчёт.docx").to_string_lossy().into_owned());
        w.pages.push(super::super::core::Page { ready:true,..Default::default() });
        let mut st = core.settings.lock().unwrap();
        st.set("providers",vec![a,b.clone()]);
        st.set("double_check",Json::obj().with("enabled",true).with("when","disputed").with("provider","public"));
        st.set("mode","agent");
    }
    let view = safety_api(&core,"check_privacy",&params).unwrap();
    assert!(view.get("confirm").bool_or(false));
    assert!(view.get("only_disputed").bool_or(false));
    assert!(view.get("agent").bool_or(false));
    assert_eq!(view.get("routes").as_arr().len(),2);
    assert!(!view.get("routes").idx(0).get("masked").bool_or(true));
    assert!(view.get("routes").idx(1).get("masked").bool_or(false));
    assert!(view.get("image_access").bool_or(false)); // распознаёт только локальная основная
    let row = view.get("files").idx(0);
    assert_eq!(row.get("names").as_arr().len(),2);
    assert!(!row.get("masked_group").str_or("").contains('@'));
    assert!(!view.to_string().contains("secret-") && !view.to_string().contains("token=hidden"));
    assert!(!view.to_string().contains("pv-run-"));
    assert!(safety_api(&core,"start_check",&params).is_err());
    let accepted = params.clone().with("privacy_proof",view.get("proof").clone());
    assert!(super::super::privacy::verify(&core,"start_check",&accepted).is_ok());
    core.settings.lock().unwrap().set("active_provider","public");
    let changed = safety_api(&core,"check_privacy",&params).unwrap();
    assert!(!changed.get("image_access").bool_or(true));
    assert!(safety_api(&core,"start_check",&accepted).is_err());
    core.settings.lock().unwrap().set("providers",vec![b.with("base_url","http://bad@host")]);
    assert!(safety_api(&core,"check_privacy",&params).is_err());
    assert_eq!(model.calls.load(Ordering::SeqCst),0);
    std::fs::remove_dir_all(&core.data_dir).unwrap();
}

#[test]
fn revision_replaced_while_model_runs_cannot_publish_or_cache_result() {
    let _vault = super::super::vault::TEST_VAULT_ROTATION
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (entered, wait) = mpsc::channel();
    let (release, blocker) = mpsc::channel();
    let model = Arc::new(BlockingModel {
        entered,
        release: Mutex::new(blocker),
        calls: AtomicUsize::new(0),
    });
    let (core, ids, rx) = fixture("revision-flight", model, |_, _| {});
    prepare_safety_fixture(&core, false);
    let params = Json::obj().with("id", &ids[0]).with("grade", 5);
    safety_api(&core, "set_override", &params).unwrap();
    safety_api(&core, "journal_add", &Json::obj()).unwrap();
    let paths = core
        .ws
        .lock()
        .unwrap()
        .works
        .iter()
        .map(|w| w.path.clone())
        .collect::<Vec<_>>();
    safety_api(
        &core,
        "start_check",
        &Json::obj()
            .with("ids", vec![ids[0].clone()])
            .with("fresh", true),
    )
    .unwrap();
    wait.recv_timeout(Duration::from_secs(8)).unwrap();
    std::fs::write(&paths[0], "Вместо первой работы совершенно другой ответ").unwrap();
    std::fs::write(&paths[1], "Изменилась другая работа").unwrap();
    assert!(safety_api(&core, "set_override", &params).is_err());
    assert!(safety_api(
        &core,
        "set_override",
        &Json::obj().with("id", &ids[1]).with("grade", 5)
    )
    .is_err());
    for name in [
        "journal_add",
        "export_feedback",
        "report_preview",
        "moodle_ws_push",
    ] {
        assert_eq!(
            safety_api(&core, name, &Json::obj()).unwrap_err(),
            super::super::api::LOCK_MESSAGE
        );
    }
    assert!(safety_api(&core,"journal_export",&Json::obj().with("path",&paths[0]).with("format","xlsx")).is_err());
    assert_eq!(std::fs::read_to_string(&paths[0]).unwrap(),"Вместо первой работы совершенно другой ответ");
    release.send(()).unwrap();
    finished(&rx);
    {
        let ws = core.ws.lock().unwrap();
        let o = &ws.outcomes[&ids[0]];
        assert_eq!(o.final_grade(), None);
        assert!(o.fingerprint.is_empty());
        assert_eq!(ws.works[0].past_grades.len(), 1);
        assert!(ws.works[0].visible.contains("другой ответ"));
    }
    assert!(core.journal.lock().unwrap().entries[0].stale_grade());
    std::fs::remove_dir_all(&core.data_dir).unwrap();
}
