// Host API v2 WebSocket transport for DaFeiYu over remote.deepwood.cn (/ws).
// Supports both request/response RPCs and unsolicited push events from pet-kernel
// (channels: "pet" and "agy") with automatic reconnect.

let socket = null;
let opening = null;
let seq = 0;
let reconnectTimer = null;
let closedByReplacement = false;

const pending = new Map(); // id -> { resolve, reject }
const eventListeners = new Set();
const stateListeners = new Set();

function notifyState(state, detail = "") {
  for (const fn of stateListeners) {
    try { fn(state, detail); } catch {}
  }
}

function failAll(reason) {
  for (const p of pending.values()) p.reject(new Error(reason));
  pending.clear();
}

export function onRemoteEvent(fn) {
  eventListeners.add(fn);
  return () => eventListeners.delete(fn);
}

export function onConnectionState(fn) {
  stateListeners.add(fn);
  return () => stateListeners.delete(fn);
}

export function connect() {
  if (socket && socket.readyState === WebSocket.OPEN) {
    return Promise.resolve(socket);
  }
  if (opening) return opening;
  closedByReplacement = false;
  notifyState("connecting", "正在连接电脑上的大肥鱼…");

  opening = new Promise((resolve, reject) => {
    const proto = location.protocol === "https:" ? "wss" : "ws";
    const ws = new WebSocket(`${proto}://${location.host}/ws`);

    ws.onopen = () => {
      socket = ws;
      opening = null;
      if (reconnectTimer) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      notifyState("open", "已连上电脑上的大肥鱼");
      resolve(ws);
    };

    ws.onerror = () => {
      opening = null;
      notifyState("error", "连不上中继，请确认配对链接仍有效");
      reject(new Error("连不上中继。配对可能已过期，请在电脑上重新打开配对链接。"));
    };

    ws.onclose = () => {
      if (socket === ws) socket = null;
      opening = null;
      failAll("和电脑的连接暂时中断");
      if (!closedByReplacement) {
        notifyState("offline", "连接中断，正在自动重连…");
        scheduleReconnect();
      }
    };

    ws.onmessage = (e) => {
      let frame;
      try {
        frame = JSON.parse(e.data);
      } catch {
        return;
      }
      if (frame.v === 2) {
        if (frame.type === "error") {
          const msg =
            frame.reason === "host_offline"
              ? "电脑上的大肥鱼当前不在线，请确认大肥鱼.app 已开启远程控制。"
              : `中继错误：${frame.reason || "unknown"}`;
          notifyState("host_offline", msg);
          failAll(msg);
        } else if (frame.type === "replaced") {
          closedByReplacement = true;
          const msg = "这条配对链接已在另一个浏览器打开，本页已断开。";
          notifyState("replaced", msg);
          failAll(msg);
        }
        return;
      }
      if (frame.type === "event") {
        const ev = frame.event || {};
        for (const fn of eventListeners) {
          try { fn(ev.channel, ev.data); } catch {}
        }
      } else if (frame.type === "response") {
        const p = pending.get(frame.id);
        if (!p) return;
        pending.delete(frame.id);
        if (frame.ok) p.resolve(frame.result);
        else p.reject(new Error(frame.error || "请求失败"));
      }
    };
  });
  return opening;
}

function scheduleReconnect() {
  if (reconnectTimer || closedByReplacement) return;
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connect().catch(() => scheduleReconnect());
  }, 2500);
}

export function forceReconnect() {
  closedByReplacement = false;
  if (socket) {
    try { socket.close(); } catch {}
    socket = null;
  }
  opening = null;
  return connect();
}

export async function remoteCall(method, params = {}) {
  const ws = await connect();
  const id = `dfy-${Date.now().toString(36)}-${++seq}`;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      if (pending.delete(id)) {
        reject(new Error(`请求超时 (${method})`));
      }
    }, 30000);
    pending.set(id, {
      resolve: (val) => {
        clearTimeout(timer);
        resolve(val);
      },
      reject: (err) => {
        clearTimeout(timer);
        reject(err);
      },
    });
    ws.send(
      JSON.stringify({
        protocolVersion: 2,
        type: "request",
        id,
        method,
        params,
      }),
    );
  });
}
