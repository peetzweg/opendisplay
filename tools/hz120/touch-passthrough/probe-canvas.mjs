// List canvas elements (3D viewers) on the tab with their viewport rects.
const port = 9222;
const t = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json())
  .find((x) => x.type === "page" && x.url.includes(process.argv[2] || ""));
const ws = new WebSocket(t.webSocketDebuggerUrl);
await new Promise((ok) => (ws.onopen = ok));
ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id === 1) { console.log(JSON.stringify(d.result.result.value, null, 1)); ws.close(); } };
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { returnByValue: true, expression: `
  ({ viewport: [innerWidth, innerHeight], scrollY,
     canvases: [...document.querySelectorAll('canvas')].map(c => { const r = c.getBoundingClientRect();
       return { id: c.id, cls: String(c.className).slice(0, 60), x: Math.round(r.x), y: Math.round(r.y),
                w: Math.round(r.width), h: Math.round(r.height), touchAction: getComputedStyle(c).touchAction,
                parent: (c.parentElement && (c.parentElement.id || String(c.parentElement.className).slice(0,60))) || '' }; }),
     iframes: [...document.querySelectorAll('iframe')].map(f => { const r = f.getBoundingClientRect();
       return { src: (f.src || '').slice(0, 80), x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) }; }).filter(f => f.w > 100) })` } }));
