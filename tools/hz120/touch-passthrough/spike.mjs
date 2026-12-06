#!/usr/bin/env node
// Spike: does a page in debug Chrome behave like mobile when it gets real
// touch events through the DevTools protocol? No OpenDisplay involved.
//
//   node spike.mjs [--port 9222] [--url <substring of the tab's URL>] [--reload]
//
// Enables touch emulation on the tab (so the page sees a touch device),
// installs a passive event counter, injects a tap, a double tap, a long
// press, a one-finger drag, a two-finger pinch and a two-finger pan at the
// viewport centre, and prints what the page received.

const args = Object.fromEntries(process.argv.slice(2).reduce((a, v, i, all) => {
  if (v.startsWith("--")) a.push([v.slice(2), all[i + 1] && !all[i + 1].startsWith("--") ? all[i + 1] : true]);
  return a;
}, []));
const port = Number(args.port || 9222);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const pages = targets.filter((t) => t.type === "page" && !t.url.startsWith("devtools://"));
const target = args.url ? pages.find((t) => t.url.includes(args.url)) : pages[0];
if (!target) {
  console.error("no matching tab. Open tabs:\n" + pages.map((t) => "  " + t.url).join("\n"));
  process.exit(2);
}
console.log(`tab: ${target.title} — ${target.url}`);

const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
let nextId = 1;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
};
const send = (method, params = {}) => new Promise((resolve) => {
  const id = nextId++;
  pending.set(id, resolve);
  ws.send(JSON.stringify({ id, method, params }));
});
const evaluate = async (expression) =>
  (await send("Runtime.evaluate", { expression, returnByValue: true })).result?.result?.value;

await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 10 });
if (args.reload) {
  await send("Page.reload", {});
  await sleep(4000);
}

await evaluate(`(() => {
  const log = window.__odlog = { counts: {}, trusted: {}, maxTouches: 0, pointerTypes: {}, first: {} };
  const note = (e) => {
    log.counts[e.type] = (log.counts[e.type] || 0) + 1;
    if (e.isTrusted) log.trusted[e.type] = (log.trusted[e.type] || 0) + 1;
    if (e.touches) log.maxTouches = Math.max(log.maxTouches, e.touches.length);
    if (e.pointerType) log.pointerTypes[e.pointerType] = (log.pointerTypes[e.pointerType] || 0) + 1;
    if (!log.first[e.type] && (e.clientX !== undefined || e.touches)) {
      const p = e.touches && e.touches[0] ? e.touches[0] : e;
      log.first[e.type] = [Math.round(p.clientX), Math.round(p.clientY)];
    }
  };
  for (const t of ["touchstart","touchmove","touchend","touchcancel","pointerdown","pointermove",
                   "pointerup","click","dblclick","contextmenu","wheel","gesturestart","mousedown"])
    window.addEventListener(t, note, { capture: true, passive: true });
  return true;
})()`);

const vp = await evaluate(`({w: innerWidth, h: innerHeight, maxTouchPoints: navigator.maxTouchPoints,
  coarse: matchMedia("(pointer: coarse)").matches, ontouchstart: "ontouchstart" in window})`);
console.log("page sees:", vp);
const cx = Number(args.x || Math.round(vp.w / 2)), cy = Number(args.y || Math.round(vp.h / 2));
const STEPS = Number(args.steps || 25);   // 16 ms apart: 25 = 0.4 s, 75 = 1.2 s

const touch = (type, points) => send("Input.dispatchTouchEvent", {
  type, touchPoints: points.map(([x, y, id]) => ({ x, y, id, radiusX: 8, radiusY: 8, force: 0.5 })),
});
async function tap(x, y, hold = 60) {
  await touch("touchStart", [[x, y, 1]]); await sleep(hold); await touch("touchEnd", []);
}
async function moveFrames(from, to, steps, ids) {
  for (let i = 1; i <= steps; i++) {
    const f = i / steps;
    await touch("touchMove", from.map(([x, y], k) => [x + (to[k][0] - x) * f, y + (to[k][1] - y) * f, ids[k]]));
    await sleep(16);
  }
}

const gestures = [
  ["tap", async () => tap(cx, cy)],
  ["double tap", async () => { await tap(cx, cy); await sleep(120); await tap(cx, cy); }],
  ["long press", async () => tap(cx, cy, 700)],
  ["one-finger drag", async () => {
    await touch("touchStart", [[cx - 150, cy, 1]]);
    await moveFrames([[cx - 150, cy]], [[cx + 150, cy]], STEPS, [1]);
    await touch("touchEnd", []);
  }],
  ["two-finger pinch out", async () => {
    await touch("touchStart", [[cx - 40, cy, 1], [cx + 40, cy, 2]]);
    await moveFrames([[cx - 40, cy], [cx + 40, cy]], [[cx - 200, cy], [cx + 200, cy]], STEPS, [1, 2]);
    await touch("touchEnd", []);
  }],
  ["two-finger pan down", async () => {
    await touch("touchStart", [[cx - 60, cy - 100, 1], [cx + 60, cy - 100, 2]]);
    await moveFrames([[cx - 60, cy - 100], [cx + 60, cy - 100]], [[cx - 60, cy + 100], [cx + 60, cy + 100]], 25, [1, 2]);
    await touch("touchEnd", []);
  }],
];
const only = args.only ? String(args.only).split(",") : null;
gestures.push(["two-finger pinch in", async () => {
  await touch("touchStart", [[cx - 200, cy, 1], [cx + 200, cy, 2]]);
  await moveFrames([[cx - 200, cy], [cx + 200, cy]], [[cx - 40, cy], [cx + 40, cy]], STEPS, [1, 2]);
  await touch("touchEnd", []);
}]);
for (const [name, run] of gestures) {
  if (only && !only.some((o) => name.includes(o))) continue;
  console.log(`-> ${name}`);
  await run();
  await sleep(1500);
}
console.log("page received:", JSON.stringify(await evaluate("window.__odlog"), null, 1));
ws.close();
