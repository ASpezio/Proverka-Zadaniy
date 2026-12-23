"use strict";
// Recording and editing primitives only. Network, permissions and lifecycle are in chat.js.
window.ChatDictation = (() => {
  const maxBytes = 10 * 1024 * 1024, maxMs = 120000;
  // Conventional multipart endpoints expect an entire container per request. A
  // timeslice from the middle of a single WebM is NOT a standalone audio file.
  function capture(stream, mime, live, callbacks) {
    let recorder, timer, audio, analyser, source, stopped = false, discarded = false;
    let bytes = 0, quiet = 0, heard = false;
    const tracks = stream.getTracks();
    if (live) {
      try {
        audio = new AudioContext();
        source = audio.createMediaStreamSource(stream);
        analyser = audio.createAnalyser();
        analyser.fftSize = 512;
        source.connect(analyser); // Never connect the mic to a speaker.
        audio.resume().catch(() => {});
      } catch (_) { analyser = null; }
    }
    const samples = new Uint8Array(512);
    function release() {
      clearInterval(timer);
      for (const track of tracks) track.stop();
      if (audio) { audio.close().catch(() => {}); audio = null; }
    }
    function stop(discard = false) {
      stopped = true;
      if (discard) discarded = true;
      clearInterval(timer);
      if (recorder?.state === "recording") recorder.stop();
      release();
    }
    function startClip() {
      if (stopped) return;
      const rec = recorder = new MediaRecorder(stream, {mimeType: mime, audioBitsPerSecond: 64000});
      const parts = [];
      let startedAt;
      quiet = 0; heard = false;
      rec.ondataavailable = ({data}) => {
        if (discarded || !data.size) return;
        bytes += data.size;
        if (bytes > maxBytes) { stop(true); callbacks.error("Суммарный размер записи превысил 10 МиБ."); }
        else parts.push(data);
      };
      rec.onerror = () => { if (!discarded) { stop(true); callbacks.error("Ошибка записи звука."); } };
      rec.onstop = () => {
        clearInterval(timer);
        if (discarded) return;
        // Final dataavailable is guaranteed to precede stop. Start the new clip
        // synchronously, without waiting for encoding, network or recognition.
        const blob = new Blob(parts, {type: rec.mimeType});
        parts.length = 0;
        if (blob.size) callbacks.enqueue(blob);
        if (stopped) { release(); callbacks.done(); return; }
        if (!callbacks.hasRoom()) {
          stopped = true; release(); callbacks.full(); callbacks.done(); return;
        }
        try { startClip(); } catch (e) { stop(true); callbacks.error(e.message); }
      };
      rec.start(500); // slices are assembled *within* this recorder, never sent individually.
      if (!live) return;
      startedAt = performance.now();
      timer = setInterval(() => {
        if (rec.state !== "recording") return;
        const now = performance.now(), age = now - startedAt;
        if (analyser && audio?.state === "running") {
          analyser.getByteTimeDomainData(samples);
          let power = 0;
          for (const s of samples) power += ((s - 128) / 128) ** 2;
          if (power / samples.length > 0.00006) { heard = true; quiet = 0; }
          else if (!quiet) quiet = now;
        }
        // Prefer a gap in speech, but long uninterrupted speech must still appear.
        if (age >= 4200 || (age >= 1900 && heard && quiet && now - quiet >= 350)) {
          clearInterval(timer); rec.stop();
        }
      }, 90);
    }
    try { startClip(); } catch (e) { stop(true); throw e; }
    return {stop};
  }

  // A dictation must not delete the user's selection or steal the caret from
  // manual edits. Insert at the caret for collapsed selections; otherwise after
  // the selection. Only a *provisional*, still-owned hypothesis may be replaced.
  function editor(box, changed) {
    let slot = null, lastFinal = -1, ignoreThrough = -1, currentHypothesis = -1;
    const modified = () => {
      // If the user typed, their entire new draft belongs to them. Never roll it
      // back, even when the recognizer later revises the same spoken words.
      if (slot) { slot = null; ignoreThrough = Math.max(ignoreThrough,currentHypothesis); }
    };
    box.addEventListener("input", modified);
    function insert(raw, provisional = false) {
      const text = String(raw || "").trim();
      if (!text) return;
      const pos = box.selectionEnd ?? box.value.length;
      const prefix = pos > 0 && !/\s/.test(box.value[pos-1]) ? " " : "";
      const suffix = pos < box.value.length && !/\s/.test(box.value[pos]) ? " " : "";
      const value = prefix + text + suffix;
      box.setRangeText(value,pos,pos,"end");
      if (provisional) slot = {pos, value};
      changed();
    }
    function removeProvisional() {
      if (slot && box.value.slice(slot.pos,slot.pos+slot.value.length) === slot.value) {
        const {pos,value} = slot, end = pos+value.length, a = box.selectionStart,b = box.selectionEnd;
        const move = n => n <= pos ? n : n >= end ? n-value.length : pos;
        box.setRangeText("",pos,end,"preserve");
        box.setSelectionRange(move(a),move(b));
        changed();
      }
      slot = null;
    }
    function speech(event) {
      removeProvisional();
      // Results are an indexed snapshot; a browser can repeat already final items.
      const interim = [];
      for (let i=Math.max(lastFinal+1,ignoreThrough+1); i<event.results.length; i++) {
        const result = event.results[i], text = result[0]?.transcript || "";
        if (result.isFinal) { insert(text); lastFinal=i; }
        else { interim.push(text); currentHypothesis=i; }
      }
      if (interim.length) insert(interim.join(" "),true);
    }
    return {insert,speech,close(keepLastHypothesis = false) {
      // Some engines end without a final event. A normal stop keeps the last
      // visible wording as an editable draft; cancellation drops only our own
      // unedited provisional range, never the user's edits or finalized phrases.
      if (!keepLastHypothesis) removeProvisional();
      slot = null; box.removeEventListener("input",modified);
    }};
  }
  return {capture,editor,maxMs};
})();
