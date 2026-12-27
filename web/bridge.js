// What the web version of HexaTV needs from the browser. Called from src/web.rs.

export const less_motion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

export function get_setting(key) {
  try { return localStorage.getItem(key) ?? undefined; } catch { return undefined; }
}
export function set_setting(key, value) {
  try { localStorage.setItem(key, value); } catch { /* private window or full */ }
}

// Keys only count while the canvas has the focus. After a pause or another app it may have lost it.
const awake = () => {
  const on = document.activeElement;
  if (!on || on === document.body || on === document.documentElement) document.getElementById("app")?.focus({ preventScroll: true });
};
addEventListener("keydown", awake, true);
addEventListener("focus", awake);

const droid = globalThis.Droid;
export const is_tv = () => !!droid?.tv?.();
export const is_app = () => !!droid;
export const can_back = (on) => { globalThis.hexaCanBack = on };
export const secure = () => location.protocol === "https:" && !droid;
// A link such as …/HexaTV/#add&list=https%3A%2F%2F… adds a list of channels. What follows # is never sent to a server.
export function page_add() {
  if (!location.hash.startsWith("#add&")) return undefined;
  const t = location.hash.slice(5);
  history.replaceState(null, "", location.pathname);
  return t;
}

// ---------- Downloads ----------
const loads = new Map();
let last = 0;
export function net_start(url) {
  const id = ++last, stop = new AbortController(), l = { all: [], end: undefined, stop, wake: undefined };
  loads.set(id, l);
  (async () => {
    // Android fetches it for the page, which may not read other servers by itself.
    const r = await fetch(droid ? "/net?u=" + encodeURIComponent(url) : url, { signal: stop.signal, referrerPolicy: "no-referrer", credentials: "omit" });
    if (!r.ok) { l.end = r.status === 504 && droid ? "The server cannot be reached. Is the address right?" : String(r.status); return; }
    const from = r.body.getReader();
    for (;;) {
      const { done, value } = await from.read();
      if (done) break;
      l.all.push(value);
      // No faster than it is read.
      if (l.all.length > 24) await new Promise((go) => { l.wake = go; });
    }
    l.end = "";
  })().catch(() => { l.end ??= droid ? "The download broke off." : "The browser cannot get this. Most providers do not let websites read their lists; the HexaTV app can."; });
  return id;
}
export function net_take(id) {
  const l = loads.get(id), b = l?.all.shift();
  if (l?.wake && l.all.length < 8) { l.wake(); l.wake = undefined; }
  return b;
}
export const net_end = (id) => loads.get(id)?.end;
export function net_stop(id) {
  const l = loads.get(id);
  loads.delete(id);
  l?.stop.abort();
  l?.wake?.();
}

// ---------- Television, behind the canvas ----------
const tv = document.getElementById("tv");
let state = "", hls, turn = 0, code;
const library = () => code ??= new Promise((ok, no) => {
  const s = document.createElement("script");
  s.src = "hls.js"; s.onload = ok; s.onerror = () => { code = undefined; no(new Error("hls.js is missing")); };
  document.head.append(s);
});
if (droid) document.documentElement.style.background = document.body.style.background = "transparent";
else {
  tv.addEventListener("playing", () => { if (turn && state) state = "playing"; });
  tv.addEventListener("ended", () => { if (state) state = "The channel ended."; });
  tv.addEventListener("error", () => { if (state && tv.hasAttribute("src")) state = "It is off the air, or browsers cannot play its format."; });
}
const clear = () => {
  turn++;
  hls?.destroy(); hls = undefined;
  tv.pause(); tv.removeAttribute("src"); tv.load();
};
export function tv_play(url, agent) {
  if (droid) { droid.tvPlay(url, agent); return; }
  clear();
  state = "loading";
  const mine = turn;
  const go = () => tv.play().catch((e) => { if (mine === turn && e.name === "NotAllowedError") state = "The browser wants a touch first. Choose the channel again."; });
  (async () => {
    if (/\.(mp4|webm|mp3|aac|ogg)$/i.test(new URL(url).pathname)) { tv.src = url; return go(); }
    await library();
    if (mine !== turn) return;
    if (!globalThis.Hls.isSupported()) { tv.src = url; return go(); }
    hls = new Hls({ maxBufferLength: 20, backBufferLength: 10 });
    hls.on(Hls.Events.ERROR, (_, d) => {
      if (!d.fatal || mine !== turn) return;
      state = d.type === Hls.ErrorTypes.NETWORK_ERROR ? "It is off the air, or its provider does not let websites play it. The HexaTV app has no such limit." : "Browsers cannot play its format.";
    });
    hls.on(Hls.Events.MANIFEST_PARSED, go);
    hls.loadSource(url);
    hls.attachMedia(tv);
  })().catch(() => { if (mine === turn) state = "This address cannot be opened."; });
}
export function tv_stop() {
  if (droid) droid.tvStop(); else { clear(); state = ""; }
}
export const tv_state = () => droid ? droid.tvState() : state;
export function tv_volume(v) { if (droid) droid.tvVolume(v); else { tv.volume = v; } }
let place = "";
export function tv_place(x, y, w, h) {
  const p = [x, y, w, h].map(Math.round), t = p.join();
  if (t === place) return;
  place = t;
  if (droid) { droid.tvPlace(...p); return; }
  const d = devicePixelRatio, on = p[2] > 1;
  Object.assign(tv.style, { display: on ? "block" : "none", left: x / d + "px", top: y / d + "px", width: w / d + "px", height: h / d + "px" });
}

// ---------- The page for phones ----------
export const serve = (port, id, page, sent) => droid.serve(port, id, page, sent);
export const served = () => droid.served() || undefined;
export const serve_stop = () => droid.serveStop();
