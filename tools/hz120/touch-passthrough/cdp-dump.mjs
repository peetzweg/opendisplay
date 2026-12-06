// node cdp-dump.mjs --port 9333  -> prints {info, log, now} from the touch-test tab.
const i = process.argv.indexOf("--port");
const port = Number(i > 0 ? process.argv[i + 1] : 9333);
const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const t = targets.find((x) => x.type === "page" && x.url.includes("touch-test.html"));
if (!t) { console.error("no touch-test.html tab on port " + port); process.exit(2); }
const ws = new WebSocket(t.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id !== 1) return;
  const r = msg.result && msg.result.result;
  if (!r || r.subtype === "error" || msg.error) { console.error("evaluate failed", JSON.stringify(msg)); process.exit(3); }
  // process.exit() would truncate a piped stdout; exit from the write callback.
  process.stdout.write(JSON.stringify(r.value), () => process.exit(0));
};
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: {
  expression: "({info: window.__odinfo && window.__odinfo(), log: window.__odlog, now: Date.now()})",
  returnByValue: true } }));
setTimeout(() => { console.error("timeout"); process.exit(4); }, 15000);
