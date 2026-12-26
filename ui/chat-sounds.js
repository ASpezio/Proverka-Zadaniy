"use strict";
// Keep the independent WebAudio registry but inherit the application's choices.
// Until settings arrive the chat is silent; each event rechecks current settings.
let chatSoundSettings={sound:false};
// Imported audio can be replaced in the main window under the same filename.
SND.freshFileSounds=true;
function settings(){return chatSoundSettings;}
function setChatSoundSettings(prefs) {
  if(prefs && typeof prefs==="object") chatSoundSettings=prefs;
}
function primeChatAudio() {
  if(!SND.enabled() || SND.volume()<=0 || settings().sound_scheme==="silent")return;
  try { SND.ac(); } catch (_) {}
}
let soundQueue=Promise.resolve();
function playChatSound(event) {
  const name={sent:"pop",finished:"batch",error:"error"}[event];
  if(!name)return;
  // Serialize only preference lookup and scheduling, not reply rendering.
  soundQueue=soundQueue.then(async()=>{
    try {
      if(TAURI)setChatSoundSettings(await api("chat_sound_settings"));
      else if(typeof previewOwner==="function")setChatSoundSettings(previewOwner()?.previewChatSoundSettings?.());
      else if(window.opener?.location.origin===location.origin)setChatSoundSettings(window.opener.previewChatSoundSettings?.());
      SND.play(name);
    }catch(_) {/* Audio must never affect the dialog or its response. */}
  });
}
