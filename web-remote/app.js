import { connect, forceReconnect, onConnectionState, onRemoteEvent, remoteCall } from "/remote.js";

const state = {
  tab: "chat",
  snapshot: null,
  llm: null,
  activity: "",
  chat: [], // { id, role, text, mood, trace, ts, streaming }
  pendingSignoffs: new Map(),
  streamingMsgId: null,
  recentLocalPrompts: [], // deduplicate user_prompt_echo
};

const $ = (id) => document.getElementById(id);

function showToast(msg, ms = 2600) {
  const el = $("toast");
  el.textContent = msg;
  el.classList.remove("hidden");
  clearTimeout(showToast._t);
  showToast._t = setTimeout(() => el.classList.add("hidden"), ms);
}

function fmtTime(tsUnix) {
  if (!tsUnix) return "";
  const d = new Date(tsUnix * 1000);
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

function esc(s) {
  return String(s ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function setTab(tab) {
  state.tab = tab;
  document.querySelectorAll(".panel").forEach((el) => el.classList.remove("panel-active"));
  document.querySelectorAll(".tab-btn").forEach((el) => el.classList.remove("active"));
  $(`panel-${tab}`)?.classList.add("panel-active");
  document.querySelector(`.tab-btn[data-tab="${tab}"]`)?.classList.add("active");
  if (tab === "status") {
    renderStatus();
  }
}

function renderTopbar() {
  const snap = state.snapshot;
  if (snap) {
    $("metric-stamina").textContent = `⚡ ${Math.round(snap.stamina ?? 0)}`;
    const act = state.activity || snap.current_activity || snap.lovheim_affect || "在线待命中~";
    $("sub-status").textContent = act;
  }
}

function renderSignOffs() {
  const bar = $("signoff-bar");
  const cards = Array.from(state.pendingSignoffs.values());
  if (cards.length === 0) {
    bar.classList.add("hidden");
    bar.innerHTML = "";
    return;
  }
  bar.classList.remove("hidden");
  bar.innerHTML = cards
    .map(
      (c) => `
      <div class="signoff-card">
        <div class="item-top">
          <strong>✍️ 待签字确认：${esc(c.title)}</strong>
          <span class="pill pill-warn">${esc(c.risk_level || "medium")}</span>
        </div>
        <div class="muted">${esc(c.summary)}</div>
        ${c.diff_preview ? `<pre>${esc(c.diff_preview)}</pre>` : ""}
        <div class="signoff-actions">
          <button class="btn-danger" data-signoff-no="${esc(c.request_id)}">拒绝</button>
          <button class="btn-primary" data-signoff-yes="${esc(c.request_id)}">批准执行</button>
        </div>
      </div>
    `,
    )
    .join("");
}

function renderChat(autoScroll = true) {
  const list = $("chat-list");
  if (!state.chat.length) {
    list.innerHTML = `<div class="empty-hint">👋 嗨！我是大肥鱼。直接发消息跟我聊，或让我通过桌面感知 / 终端帮你看看电脑状态~</div>`;
    return;
  }
  list.innerHTML = state.chat
    .map((m) => {
      const cls = m.role === "user" ? "msg msg-user" : "msg msg-assistant";
      const traces = (m.trace || [])
        .slice(0, 4)
        .map((t) => `<span class="trace-pill">${esc(t)}</span>`)
        .join("");
      const meta =
        m.role === "user"
          ? `<div class="msg-meta"><span>${fmtTime(m.ts)}</span></div>`
          : `<div class="msg-meta"><span>${fmtTime(m.ts)}</span>${m.mood ? `<span>· ${esc(m.mood)}</span>` : ""}${traces}</div>`;
      return `<div class="${cls}"><div>${esc(m.text)}</div>${meta}</div>`;
    })
    .join("");
  if (autoScroll) {
    list.scrollTop = list.scrollHeight;
  }
}

function setThinking(text) {
  const strip = $("thinking-strip");
  if (!text) {
    strip.classList.add("hidden");
  } else {
    $("thinking-text").textContent = text;
    strip.classList.remove("hidden");
  }
}

function renderStatus() {
  const snap = state.snapshot;
  if (!snap) return;
  $("phase-pill").textContent = `${snap.lifecycle_phase || "--"} · ${snap.sleep_stage || "Wake"}`;
  $("bio-grid").innerHTML = [
    ["体力 ATP", `${Math.round(snap.stamina ?? 0)} / ${Math.round(snap.stamina_cap ?? 100)}`],
    ["心率 / HRV", `${Math.round(snap.heart_rate_bpm ?? 68)} bpm · ${Math.round(snap.hrv_rmssd_ms ?? 55)}ms`],
    ["情绪心流", snap.lovheim_affect || "--"],
    ["生理周期", `第 ${Math.round(snap.cycle_day ?? 1)} 天 (${snap.hormone_phase || "-"})`],
    ["皮质醇压力", `${Math.round((snap.cortisol_stress ?? 0) * 100)}%`],
    ["好奇心", `${Math.round((snap.curiosity_drive ?? 0) * 100)}%`],
    ["贝壳钱包", `${snap.shell_coins ?? 0} 🐚`],
    ["Agent 负载", `${Math.round((snap.agent_workload ?? 0) * 100)}%`],
  ]
    .map(
      ([k, v]) =>
        `<div class="stat-box"><div class="stat-label">${esc(k)}</div><div class="stat-val">${esc(v)}</div></div>`,
    )
    .join("");

  $("bio-tags").innerHTML = (snap.somatic_tags || [])
    .map((t) => `<span class="pill">${esc(t)}</span>`)
    .join("");
  $("bio-activity").textContent = `当前状态：${state.activity || snap.current_activity || "--"}`;

  if (state.llm) {
    $("llm-active-pill").textContent = state.llm.active_provider || "auto";
  }
}

async function bootstrap() {
  try {
    const data = await remoteCall("bootstrap");
    state.snapshot = data.snapshot;
    state.llm = data.llm;
    state.activity = data.activity || "";
    state.pendingSignoffs.clear();
    for (const c of data.pending_signoffs || []) {
      state.pendingSignoffs.set(c.request_id, c);
    }
    state.chat = (data.chat_history || []).map((t, idx) => ({
      id: `hist-${idx}-${t.ts_unix}`,
      role: t.role === "user" ? "user" : "assistant",
      text: t.content,
      mood: "",
      trace: [],
      ts: t.ts_unix,
      streaming: false,
    }));
    renderTopbar();
    renderSignOffs();
    renderChat(true);
    renderStatus();
  } catch (err) {
    showToast(err.message, 4000);
  }
}

async function sendChatText(text) {
  const clean = text.trim();
  if (!clean) return;
  const now = Math.floor(Date.now() / 1000);
  state.recentLocalPrompts.push({ text: clean, ts: now });
  if (state.recentLocalPrompts.length > 8) state.recentLocalPrompts.shift();

  state.chat.push({
    id: `local-${Date.now()}`,
    role: "user",
    text: clean,
    mood: "",
    trace: [],
    ts: now,
    streaming: false,
  });
  renderChat(true);
  setThinking("正在发送给本机大肥鱼…");
  try {
    await remoteCall("chat", { text: clean });
  } catch (err) {
    setThinking(null);
    showToast(`发送失败：${err.message}`);
  }
}

function handlePetEvent(data) {
  if (!data || !data.type) return;
  switch (data.type) {
    case "modulator_snapshot":
      state.snapshot = data.snapshot;
      renderTopbar();
      if (state.tab === "status") renderStatus();
      break;

    case "user_prompt_echo": {
      const idx = state.recentLocalPrompts.findIndex(
        (p) => p.text === data.text && Math.abs((data.ts_unix || 0) - p.ts) <= 6,
      );
      if (idx >= 0) {
        state.recentLocalPrompts.splice(idx, 1);
      } else {
        state.chat.push({
          id: `desk-${Date.now()}`,
          role: "user",
          text: data.text,
          mood: "",
          trace: ["电脑端"],
          ts: data.ts_unix || Math.floor(Date.now() / 1000),
          streaming: false,
        });
        renderChat(true);
      }
      break;
    }

    case "stream_event": {
      const { message_id, kind, delta, mood, provider } = data;
      if (kind === "thinking_start" || kind === "thinking_summary") {
        setThinking(delta || "正在思考中…");
      } else if (kind === "text_delta") {
        setThinking(null);
        let msg = state.chat.find((m) => m.id === message_id);
        if (!msg) {
          msg = {
            id: message_id,
            role: "assistant",
            text: "",
            mood: mood || "",
            trace: provider ? [provider] : [],
            ts: Math.floor(Date.now() / 1000),
            streaming: true,
          };
          state.chat.push(msg);
          state.streamingMsgId = message_id;
        }
        msg.text += delta || "";
        if (mood) msg.mood = mood;
        renderChat(true);
      } else if (kind === "done") {
        setThinking(null);
        const msg = state.chat.find((m) => m.id === message_id);
        if (msg) msg.streaming = false;
        if (state.streamingMsgId === message_id) state.streamingMsgId = null;
      } else if (kind === "activity") {
        state.activity = delta || state.activity;
        renderTopbar();
      }
      break;
    }

    case "assistant_message": {
      setThinking(null);
      const text = data.text || "";
      if (!text) break;
      const last = state.chat[state.chat.length - 1];
      if (last && last.role === "assistant" && (last.streaming || last.text.trim() === text.trim())) {
        last.text = text;
        last.mood = data.mood || last.mood;
        last.trace = data.tool_trace || last.trace;
        last.streaming = false;
      } else {
        state.chat.push({
          id: `asst-${Date.now()}`,
          role: "assistant",
          text,
          mood: data.mood || "",
          trace: data.tool_trace || [],
          ts: Math.floor(Date.now() / 1000),
          streaming: false,
        });
      }
      if (state.chat.length > 120) state.chat.splice(0, state.chat.length - 120);
      renderChat(true);
      break;
    }

    case "sign_off_request":
      state.pendingSignoffs.set(data.request_id, data);
      renderSignOffs();
      showToast(`✍️ 大肥鱼请求签字确认：${data.title}`, 4500);
      break;

    case "signoff_resolved":
      state.pendingSignoffs.delete(data.request_id);
      renderSignOffs();
      break;

    case "stem_notice":
      if (data.message) showToast(data.message, 3500);
      break;
  }
}

// Event bindings
onConnectionState((st, detail) => {
  const badge = $("conn-badge");
  if (st === "open") {
    badge.className = "pill pill-ok";
    badge.textContent = "已连本机";
    bootstrap();
  } else if (st === "connecting") {
    badge.className = "pill pill-warn";
    badge.textContent = "连接中…";
  } else {
    badge.className = "pill pill-err";
    badge.textContent = st === "replaced" ? "已被接管" : "已断开";
    if (detail) $("sub-status").textContent = detail;
  }
});

onRemoteEvent((channel, data) => {
  if (channel === "pet") handlePetEvent(data);
});

document.querySelectorAll(".tab-btn").forEach((btn) => {
  btn.addEventListener("click", () => setTab(btn.dataset.tab));
});

$("btn-reconnect").addEventListener("click", () => {
  forceReconnect().catch((e) => showToast(e.message));
});

$("chat-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const inp = $("chat-input");
  const val = inp.value;
  if (!val.trim()) return;
  inp.value = "";
  inp.style.height = "auto";
  sendChatText(val);
});

$("chat-input").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    $("chat-form").requestSubmit();
  }
});
$("chat-input").addEventListener("input", (e) => {
  e.target.style.height = "auto";
  e.target.style.height = `${Math.min(e.target.scrollHeight, 120)}px`;
});

document.addEventListener("click", async (e) => {
  const btn = e.target.closest("button");
  if (!btn) return;

  if (btn.dataset.chat) {
    sendChatText(btn.dataset.chat);
    return;
  }
  if (btn.dataset.action === "pet") {
    await remoteCall("pet", { intensity: 0.9 }).catch((err) => showToast(err.message));
    showToast("✋ 摸了摸大肥鱼~");
    return;
  }
  if (btn.dataset.action === "query_status") {
    await remoteCall("command", { action: "query_status" }).catch((err) => showToast(err.message));
    return;
  }
  if (btn.dataset.feed) {
    await remoteCall("feed", { item_id: btn.dataset.feed }).catch((err) => showToast(err.message));
    showToast("🍽️ 已投喂给大肥鱼！");
    return;
  }
  if (btn.dataset.model) {
    await remoteCall("command", { action: "switch_model", provider: btn.dataset.model }).catch((err) =>
      showToast(err.message),
    );
    showToast(`🧠 已切换大脑：${btn.dataset.model}`);
    return;
  }
  if (btn.dataset.cmd) {
    await remoteCall("command", { action: btn.dataset.cmd }).catch((err) => showToast(err.message));
    showToast(`已发送指令：${btn.dataset.cmd}`);
    return;
  }
  if (btn.dataset.signoffYes || btn.dataset.signoffNo) {
    const reqId = btn.dataset.signoffYes || btn.dataset.signoffNo;
    const approved = Boolean(btn.dataset.signoffYes);
    try {
      await remoteCall("signoff", { request_id: reqId, approved });
      state.pendingSignoffs.delete(reqId);
      renderSignOffs();
      showToast(approved ? "✅ 已签字批准" : "🚫 已拒绝执行");
    } catch (err) {
      showToast(err.message);
    }
  }
});

// Boot WebSocket connection
connect().catch(() => {});
