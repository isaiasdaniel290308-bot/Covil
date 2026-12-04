// Covil: esconde a interface do Piik e controla o motor dele por dentro.
(() => {
  if (window.__covil) return;
  try { localStorage.setItem("piik:ui-lang", "en"); } catch (e) {}
  const send = (o) => { try { window.ipc.postMessage(JSON.stringify(o)); } catch (e) {} };
  const CSS = `
    html, body { background: #000 !important; overflow: hidden !important; }
    body * { visibility: hidden !important; animation: none !important; transition: none !important; }
    video.covil-stage {
      visibility: visible !important; position: fixed !important; inset: 0 !important;
      left: 0 !important; top: 0 !important; width: 100vw !important; height: 100vh !important;
      max-width: none !important; max-height: none !important; object-fit: contain !important;
      z-index: 2147483647 !important; background: #000 !important; transform: none !important;
      border-radius: 0 !important; margin: 0 !important; filter: none !important; opacity: 1 !important;
    }`;
  const addCss = () => {
    if (document.getElementById("covil-css") || !document.head) return;
    const s = document.createElement("style"); s.id = "covil-css"; s.textContent = CSS;
    document.head.appendChild(s);
  };
  const q = (s, r) => (r || document).querySelector(s);
  const qa = (s, r) => [...(r || document).querySelectorAll(s)];
  const aria = (l) => q(`button[aria-label="${l}"]`);
  const isHost = () => !/\/r\//.test(location.pathname);
  let want = null;          // "share" quando o Covil pediu para transmitir
  let last = {};
  const emit = (key, obj) => {
    const j = JSON.stringify(obj);
    if (last[key] === j) return;
    last[key] = j; send(obj);
  };
  const picker = () => q(".lr-source-picker");
  const tabBtn = (t) => q(`.lr-source-picker button[id$="-${t}"]`);

  function readSources() {
    const p = picker(); if (!p) return null;
    const tabs = ["window", "display", "browser"].filter((t) => { const b = tabBtn(t); return b && !b.disabled; });
    const active = (tabs.find((t) => tabBtn(t).classList.contains("is-selected"))) || "";
    const list = qa("[data-native-source]", p).map((b) => {
      const img = q("img", b);
      return { key: b.getAttribute("data-native-source"), title: (q("strong", b) || b).innerText.trim() || b.getAttribute("aria-label") || "", preview: img ? img.src : null };
    });
    const pill = q(".lr-pill", p);
    const loading = !!q(".lr-source-picker-status .lr-spin", p);
    return { t: "sources", tabs, active, list, loading, issue: pill ? pill.innerText.trim() : "" };
  }

  function inviteUrl() {
    const el = q(".lr-invite-url");
    if (!el) return null;
    const v = (el.value || el.getAttribute("href") || el.innerText || "").trim();
    return /^https?:\/\/.+\/r\//.test(v) ? v : null;
  }

  function tick() {
    addCss();
    // vídeo principal
    const vids = qa("video").filter((v) => v.videoWidth > 0 || v.srcObject);
    vids.sort((a, b) => (b.videoWidth * b.videoHeight) - (a.videoWidth * a.videoHeight));
    qa("video.covil-stage").forEach((v) => { if (v !== vids[0]) v.classList.remove("covil-stage"); });
    const v = vids[0];
    if (v) {
      v.classList.add("covil-stage");
      if (v.paused) { const p = v.play(); if (p && p.catch) p.catch(() => {}); }
      if (isHost()) v.muted = true;
    }
    if (!isHost()) {
      const tap = aria("Tap to play") || aria("Play");
      if (tap && (!v || v.paused)) tap.click();
    }
    const led = q(".lr-leds");
    emit("st", { t: "status", host: isHost(), server: led ? /connected/i.test(led.getAttribute("aria-label") || "") && !/not/i.test(led.getAttribute("aria-label") || "") : false,
      w: v ? v.videoWidth : 0, h: v ? v.videoHeight : 0, playing: !!(v && !v.paused),
      sharing: isHost() && !!aria("Stop sharing") });
    if (isHost()) {
      if (want === "share" && !picker() && !aria("Stop sharing")) {
        const b = q("#host-start-share"); if (b && !b.disabled) b.click();
      }
      const s = readSources();
      if (s) emit("src", s); else last.src = null;
      const inv = inviteUrl();
      if (inv) emit("inv", { t: "invite", url: inv });
      if (aria("Stop sharing")) want = null;
    }
  }

  window.__covil = {
    share() { want = "share"; tick(); },
    tab(t) { const b = tabBtn(t); if (b) b.click(); },
    pick(key) {
      const b = q(`[data-native-source="${CSS_ESC(key)}"]`); if (!b) return;
      b.click();
      setTimeout(() => { const f = q(".lr-source-picker-footer button"); if (f && !f.disabled) f.click(); else b.click(); }, 250);
    },
    browser() {
      const t = tabBtn("browser"); if (t) t.click();
      setTimeout(() => { const o = q(".lr-source-picker .lr-source-option.is-action"); if (o) o.click(); }, 300);
    },
    cancel() { want = null; const c = q(".lr-source-picker-close"); if (c) c.click(); },
    stop() { want = null; const s = aria("Stop sharing"); if (s) s.click(); },
    volume(x) { qa("video").forEach((v) => { v.volume = Math.max(0, Math.min(1, x)); }); },
  };
  const CSS_ESC = (s) => (window.CSS && CSS.escape) ? CSS.escape(s) : String(s).replace(/"/g, '\\"');
  setInterval(tick, 400);
  document.addEventListener("DOMContentLoaded", tick);
})();
