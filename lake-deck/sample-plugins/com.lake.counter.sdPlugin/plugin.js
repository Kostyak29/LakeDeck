// Reference Elgato Stream Deck SDK v2 / OpenActionAPI plugin (zero npm deps; Node 20+ native WebSocket)
const args = process.argv.slice(2);
const getArg = (flag) => {
  const idx = args.indexOf(flag);
  return idx >= 0 && idx + 1 < args.length ? args[idx + 1] : null;
};

const port = getArg("-port");
const pluginUUID = getArg("-pluginUUID");
const registerEvent = getArg("-registerEvent") || "registerPlugin";

if (!port || !pluginUUID) {
  console.error("Missing -port or -pluginUUID");
  process.exit(1);
}

const state = new Map(); // context -> { count, step, color }

function makeSvgDataUri(count, color) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 144 144">
    <rect width="144" height="144" fill="#151226"/>
    <rect x="8" y="8" width="128" height="128" rx="12" fill="none" stroke="${color}" stroke-width="6"/>
    <text x="72" y="84" font-family="monospace" font-size="50" font-weight="bold" text-anchor="middle" fill="${color}">${count}</text>
  </svg>`;
  return "data:image/svg+xml;base64," + Buffer.from(svg).toString("base64");
}

function send(ws, obj) {
  if (ws.readyState === WebSocket.OPEN) {
    ws.send(JSON.stringify(obj));
  }
}

function render(ws, context) {
  const s = state.get(context) || { count: 0, step: 1, color: "#ffd84d" };
  send(ws, { event: "setTitle", context, payload: { title: `#${s.count}`, target: 0 } });
  send(ws, { event: "setImage", context, payload: { image: makeSvgDataUri(s.count, s.color), target: 0 } });
}

const ws = new WebSocket(`ws://127.0.0.1:${port}`);

ws.addEventListener("open", () => {
  send(ws, { event: registerEvent, uuid: pluginUUID });
  send(ws, { event: "logMessage", payload: { message: "LAKE Counter plugin connected!" } });
});

ws.addEventListener("message", (ev) => {
  let msg;
  try {
    msg = JSON.parse(String(ev.data));
  } catch {
    return;
  }
  const { event, context, payload = {} } = msg;
  if (!context) return;

  if (!state.has(context)) {
    const settings = payload.settings || {};
    state.set(context, {
      count: Number(settings.count || 0),
      step: Number(settings.step || 1),
      color: settings.color || "#ffd84d",
    });
  }
  const cur = state.get(context);

  if (event === "willAppear") {
    render(ws, context);
  } else if (event === "didReceiveSettings") {
    const st = payload.settings || {};
    cur.step = Number(st.step ?? cur.step ?? 1);
    cur.color = st.color || cur.color || "#ffd84d";
    if (st.count !== undefined) cur.count = Number(st.count);
    render(ws, context);
  } else if (event === "keyDown") {
    cur.count += cur.step;
    send(ws, { event: "setSettings", context, payload: cur });
    render(ws, context);
  } else if (event === "dialRotate") {
    const ticks = Number(payload.ticks || 1);
    cur.count += ticks * cur.step;
    send(ws, { event: "setSettings", context, payload: cur });
    render(ws, context);
  } else if (event === "dialDown") {
    cur.count = 0;
    send(ws, { event: "setSettings", context, payload: cur });
    send(ws, { event: "showOk", context });
    render(ws, context);
  } else if (event === "sendToPlugin") {
    if (payload.command === "reset") {
      cur.count = 0;
      send(ws, { event: "setSettings", context, payload: cur });
      send(ws, { event: "showOk", context });
      render(ws, context);
    }
  }
});
