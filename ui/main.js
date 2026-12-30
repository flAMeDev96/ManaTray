// Panel logic. Tauri provides `window.__TAURI__` (withGlobalTauri in tauri.conf.json).
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
// Strings in the current language (see i18n.js).
const { t } = window.manaI18n;

const cardsEl = document.getElementById("cards");
const refreshBtn = document.getElementById("refresh");
const intervalEl = document.getElementById("interval");
const configErrorEl = document.getElementById("config-error");
const template = document.getElementById("card-template");

// Providers with a key/token entered in the panel (system credential store).
// Hint strings live in i18n.js; omitted `placeholder` = "API key".
// `action`: "login" = launch official login CLI, "page" = open key page
// (with `actionLabel` as button text, defaulting to "Open key page").
const AUTH_PROVIDERS = [
  { kind: "claude", title: "Claude", hints: ["auth.claude.recommended", "auth.claude.alternative"], placeholder: "sk-ant-…", action: "login", actionLabel: "login.claude" },
  { kind: "huggingface", title: "Hugging Face (ZeroGPU)", hints: ["auth.hf"], placeholder: "hf_…", action: "page", actionLabel: "keypage.token" },
  { kind: "magnific", title: "Magnific (Credits)", hints: ["auth.magnific"], action: "page" },
  { kind: "copilot", title: "GitHub Copilot", hints: ["auth.copilot"], placeholder: "github_pat_…", action: "page", actionLabel: "keypage.token" },
  { kind: "zai", title: "z.ai (GLM Coding Plan)", hints: ["auth.zai"], action: "page" },
  { kind: "minimax", title: "MiniMax (M Plan)", hints: ["auth.minimax"], placeholder: "sk-cp-…", action: "page" },
  { kind: "kimi", title: "Kimi Code", hints: ["auth.kimi"], action: "page" },
  { kind: "mistral", title: "Mistral (Vibe / API)", hints: ["auth.mistral"], action: "page" },
  { kind: "elevenlabs", title: "ElevenLabs", hints: ["auth.elevenlabs"], action: "page" },
  { kind: "deepl", title: "DeepL API", hints: ["auth.deepl"], action: "page" },
  { kind: "opencode", title: "OpenCode Go", hints: ["auth.opencode"], action: "page" },
  { kind: "openrouter", title: "OpenRouter", hints: ["auth.openrouter"], placeholder: "sk-or-…", action: "page" },
  { kind: "deepseek", title: "DeepSeek API", hints: ["auth.deepseek"], placeholder: "sk-…", action: "page" },
];

/** A collapsible sign-in card. Text nodes only get i18n keys;
 *  `manaI18n.apply()` populates them in the current language afterwards. */
function buildAuthCard({ kind, title, hints, placeholder, action, actionLabel }) {
  const card = document.createElement("details");
  card.className = `card auth brand-${kind}`;
  card.dataset.provider = kind;
  card.hidden = true;
  card.append(el("summary", null, title));
  for (const key of hints) {
    const p = el("p", "muted");
    p.dataset.i18nHtml = key;
    card.append(p);
  }
  // Shortcut: launch the login CLI or open the key page in the browser.
  if (action) {
    const quick = el("button", "quick-action");
    quick.type = "button";
    quick.dataset.i18n = actionLabel ?? "keypage.open";
    if (action === "login") quick.dataset.loginFor = kind; // render() disables it while login is running
    quick.addEventListener("click", () =>
      action === "login" ? startLogin(kind) : openKeyPage(kind, card.querySelector(".status")),
    );
    card.append(quick);
  }
  const input = document.createElement("input");
  input.type = "password";
  input.autocomplete = "off";
  input.spellcheck = false;
  // Label for screen readers (placeholder alone does not count).
  input.setAttribute("aria-label", title);
  if (placeholder) input.placeholder = placeholder;
  else input.dataset.i18nPlaceholder = "auth.apiKey";
  const row = el("div", "auth-row");
  const save = el("button", "save");
  save.type = "button";
  save.dataset.i18n = "auth.save";
  const clear = el("button", "clear");
  clear.type = "button";
  clear.dataset.i18n = "auth.clear";
  row.append(save, clear, el("span", "status muted"));
  card.append(input, row);
  return card;
}

// Per-card login state, panel-local only: "starting" (command in flight), "failed",
// or an error message. Whether a login is *running* comes from Rust in the snapshot
// (`login_running`), so nothing gets stuck if an event is missed.
const loginStates = new Map();
/** When a sign-in last failed per card (ms), see `applySnapshotSettings`. */
const loginFailedAt = new Map();

const isLoginRunning = (cardId) =>
  loginStates.get(cardId) === "starting" ||
  Boolean(snapshot?.providers.find((p) => p.id === cardId)?.login_running);

/** Launches the official login CLI for a card (console + browser). */
async function startLogin(cardId) {
  if (isLoginRunning(cardId)) return; // double-click: do not start twice
  loginStates.set(cardId, "starting");
  render();
  try {
    await invoke("start_login", { cardId });
    loginStates.delete(cardId); // from now on the snapshot reports "running"
  } catch (err) {
    loginStates.set(cardId, String(err));
    loginFailedAt.set(cardId, Date.now());
  }
  render();
}

/** Opens the provider's key page; errors appear in `statusEl`. */
async function openKeyPage(kind, statusEl) {
  try {
    await invoke("open_key_page", { kind });
  } catch (err) {
    if (statusEl) statusEl.textContent = String(err);
  }
}

/** "Sign in"/"Sign in again" button or "Signing in …" note for a card. */
function loginControl(p, again) {
  if (isLoginRunning(p.id)) return el("span", "login-note muted", t("login.running"));
  const state = loginStates.get(p.id);
  const box = el("span", "login-control");
  const button = el("button", "login-button", t(again ? "login.again" : "login.start"));
  button.type = "button";
  button.addEventListener("click", (e) => {
    e.stopPropagation(); // do not also trigger the row/card click
    startLogin(p.id);
  });
  box.append(button);
  if (state) box.append(el("span", "login-note muted", state === "failed" ? t("login.failed") : state));
  return box;
}

listen("login-finished", (event) => {
  const { card_id: cardId, ok } = event.payload;
  if (ok) loginStates.delete(cardId);
  else {
    loginStates.set(cardId, "failed");
    loginFailedAt.set(cardId, Date.now());
  }
  render();
});

document.getElementById("auth-cards").append(...AUTH_PROVIDERS.map(buildAuthCard));
window.manaI18n.apply();

// All sign-in cards (one per provider with a secret).
const authCards = [...document.querySelectorAll(".auth[data-provider]")];

const mainView = document.getElementById("scroll");
const settingsView = document.getElementById("settings");
const settingsToggle = document.getElementById("settings-toggle");
const viewTitle = document.getElementById("view-title");
const providerList = document.getElementById("provider-list");

let snapshot = null;
// Per provider: the function that queries "saved / not saved",
// and which providers have already been checked.
const statusUpdaters = new Map();
const statusChecked = new Set();

// ---------------------------------------------------------------------------
// Views: main panel <-> sign-in menu
// ---------------------------------------------------------------------------

function showSettings(show, readAutostart = true) {
  finishDrag();
  if (!show) clearSecretInputs();
  settingsView.hidden = !show;
  mainView.hidden = show;
  settingsToggle.setAttribute("aria-pressed", String(show));
  viewTitle.textContent = show ? t("settings") : "ManaTray";
  if (show && readAutostart) updateAutostart();
}

settingsToggle.addEventListener("click", () => showSettings(settingsView.hidden));

// ---------------------------------------------------------------------------
// Pin: widget (pinned, freely positioned) or flyout at the tray.
// Dragging the title bar pins automatically (Rust emits "panel-pinned").
// ---------------------------------------------------------------------------

const pinToggle = document.getElementById("pin-toggle");
let pinned = false;
let pinKnown = false; // already received a message from Rust? Then ignore the startup query.

/** Update the pin button label (also after a language switch). */
function updatePinLabel() {
  const text = t(pinned ? "pin.on" : "pin.off");
  pinToggle.setAttribute("aria-pressed", String(pinned));
  pinToggle.title = text;
  pinToggle.setAttribute("aria-label", text);
}

function showPinned(value) {
  pinned = Boolean(value);
  pinKnown = true;
  updatePinLabel();
}

pinToggle.addEventListener("click", () => invoke("set_pinned", { pinned: !pinned }));
listen("panel-pinned", (event) => showPinned(event.payload));
invoke("get_pinned").then((value) => {
  if (!pinKnown) showPinned(value);
});

// ---------------------------------------------------------------------------
// View: normal cards or compact (one line per quota). Rust stores the choice,
// because each view has its own window size; here it is just a class on <html>.
// ---------------------------------------------------------------------------

const compactToggle = document.getElementById("compact-toggle");
const viewRadios = [...document.querySelectorAll('input[name="view"]')];

function showCompact(value) {
  document.documentElement.classList.toggle("compact", value);
  compactToggle.setAttribute("aria-pressed", String(value));
  for (const radio of viewRadios) radio.checked = (radio.value === "compact") === value;
}

function setCompact(value) {
  showCompact(value);
  invoke("set_compact", { compact: value });
}

compactToggle.addEventListener("click", () =>
  setCompact(!document.documentElement.classList.contains("compact")),
);
for (const radio of viewRadios) {
  radio.addEventListener("change", () => setCompact(radio.value === "compact"));
}
invoke("get_compact").then(showCompact);

// ---------------------------------------------------------------------------
// Start at login. The checkbox always shows what is actually in effect;
// the tray menu has the same switch (Rust emits "autostart-changed").
// ---------------------------------------------------------------------------

const autostartBox = document.getElementById("autostart");
const autostartNote = document.getElementById("autostart-note");

function showAutostartNote(text) {
  autostartNote.textContent = text ?? "";
  autostartNote.hidden = !text;
}

/** Re-read when opening the settings: it can also be changed in system settings. */
async function updateAutostart() {
  const { enabled, available } = await invoke("get_autostart");
  autostartBox.checked = enabled;
  autostartBox.disabled = !available;
  showAutostartNote(available ? null : t("autostart.debug"));
}

autostartBox.addEventListener("change", async () => {
  showAutostartNote(null);
  try {
    await invoke("set_autostart", { enabled: autostartBox.checked });
  } catch (err) {
    showAutostartNote(String(err));
  }
});
listen("autostart-changed", (event) => (autostartBox.checked = event.payload));
// Failed from the tray menu: show the message in the settings.
listen("autostart-error", async (event) => {
  // Read the switch only once, otherwise the second answer clears the message.
  showSettings(true, false);
  await updateAutostart();
  showAutostartNote(event.payload);
});

// Linux desktop without tray icons: the panel is the whole app and can be closed.
const closeApp = document.getElementById("close-app");
closeApp.addEventListener("click", () => invoke("hide_panel"));
listen("no-tray", () => (closeApp.hidden = false));
// Perhaps it was already known before this page was loaded.
invoke("get_no_tray").then((noTray) => noTray && (closeApp.hidden = false));

// Dragging the title bar (not the buttons): Rust starts moving the window.
// Afterwards the panel stays in the new spot as a widget.
document.getElementById("titlebar").addEventListener("mousedown", (e) => {
  if (e.button !== 0 || e.target.closest("button")) return;
  e.preventDefault(); // do not select text
  invoke("start_drag");
});

// In the main panel: everything except "definitely not configured" (configured === false).
// Before the first poll (null), we show the card with "Loading …".
function isShownInMain(p) {
  return p.configured !== false;
}

// Status line in the sign-in menu.
function providerState(p) {
  if (p.configured === null) return ["pending", t("state.pending")];
  if (p.configured === false) return ["missing", t("state.missing")];
  if (p.error) return ["error", t("state.error")];
  return ["ok", p.usage?.source ? t("state.okSource", { source: p.usage.source }) : t("state.ok")];
}

function renderProviderList() {
  const sorted = sortByOrder(snapshot.providers);
  providerList.replaceChildren(
    ...sorted.map((p, index) => {
      const row = el("div", `card provider-row brand-${p.kind}`);
      const icon = el("span", "icon");
      icon.setAttribute("aria-hidden", "true");
      renderIcon(icon, p);
      const [cls, text] = providerState(p);
      // Keyboard alternative to dragging: up/down arrows.
      const moves = el("span", "move-buttons");
      moves.append(
        moveButton(p, -1, index === 0),
        moveButton(p, +1, index === sorted.length - 1),
      );
      const stateEl = el("span", `state state-${cls}`, text);
      stateEl.title = text; // full text in case it gets truncated
      row.append(icon, el("span", "name", p.display_name), stateEl);
      if (p.login && (cls === "missing" || cls === "error" || isLoginRunning(p.id) || loginStates.has(p.id))) {
        row.append(loginControl(p, cls === "error"));
      }
      row.append(moves);
      makeRowOpenAuthCard(row, p.kind);
      return row;
    }),
  );
}

/** Clicking (or pressing Enter on) a provider row expands the matching sign-in
 *  card and scrolls to it. Cards are collapsed by default so the list stays
 *  compact when many providers are enabled. */
function makeRowOpenAuthCard(row, kind) {
  const card = authCards.find((c) => c.dataset.provider === kind);
  if (!card) return; // e.g. Antigravity/ChatGPT: sign-in via their respective CLI
  row.classList.add("clickable");
  const open = () => {
    card.open = true;
    card.scrollIntoView({ behavior: "smooth", block: "start" });
    card.querySelector("input")?.focus({ preventScroll: true });
  };
  // For keyboard users: turn the name into a real button (Enter and Space then
  // work automatically, and screen readers announce it as a button).
  const nameEl = row.querySelector(".name");
  const button = el("button", "name name-button", nameEl.textContent);
  button.type = "button";
  nameEl.replaceWith(button);
  // With a mouse, clicking anywhere on the row works - except on the arrows
  // (including disabled arrows or the gap between them).
  row.addEventListener("click", (e) => {
    if (!e.target.closest(".move-buttons, .login-control, .login-note")) open();
  });
}

function moveButton(p, delta, disabled) {
  const label = t(delta < 0 ? "moveUp" : "moveDown", { name: p.display_name });
  const button = el("button", "move", delta < 0 ? "↑" : "↓");
  button.type = "button";
  button.disabled = disabled;
  button.title = label;
  button.setAttribute("aria-label", label);
  button.dataset.move = `${p.id}:${delta}`;
  button.addEventListener("click", () => moveProvider(p.id, delta));
  return button;
}

/** Moves a provider by one position (keyboard way to reorder). */
function moveProvider(id, delta) {
  const ids = sortByOrder(snapshot.providers).map((p) => p.id);
  const i = ids.indexOf(id);
  const j = i + delta;
  if (i < 0 || j < 0 || j >= ids.length) return;
  [ids[i], ids[j]] = [ids[j], ids[i]]; // swap
  saveOrder(ids);
  render();
  // Re-rendering creates new buttons: restore focus to the matching one
  // (or to the other arrow if the provider is now at the very top/bottom).
  const same = providerList.querySelector(`[data-move="${id}:${delta}"]`);
  const other = providerList.querySelector(`[data-move="${id}:${-delta}"]`);
  (same && !same.disabled ? same : other)?.focus();
}

// ---------------------------------------------------------------------------
// Appearance: System / Light / Dark (logic in theme.js)
// ---------------------------------------------------------------------------

for (const radio of document.querySelectorAll('input[name="theme"]')) {
  radio.checked = radio.value === window.manaTheme.get();
  radio.addEventListener("change", () => window.manaTheme.set(radio.value));
}

// ---------------------------------------------------------------------------
// Language: System default / Deutsch / English. Rust applies it and saves it
// in the configuration; the next snapshot carries the new language.
// ---------------------------------------------------------------------------

const languageRadios = [...document.querySelectorAll('input[name="language"]')];
const languageError = document.getElementById("language-error");

for (const radio of languageRadios) {
  radio.addEventListener("change", async () => {
    languageError.hidden = true;
    try {
      await invoke("set_language", { setting: radio.value });
    } catch (err) {
      // e.g. broken config: language then only applies until restart.
      languageError.textContent = String(err);
      languageError.hidden = false;
    }
  });
}

// ---------------------------------------------------------------------------
// Card order, stored in localStorage
// ---------------------------------------------------------------------------

const ORDER_KEY = "manatray.order";

// Order in memory; localStorage is only for persistence. If storage is missing
// or corrupted, the default order applies.
let order = (() => {
  try {
    const stored = JSON.parse(localStorage.getItem(ORDER_KEY) ?? "[]");
    return Array.isArray(stored) ? stored.filter((id) => typeof id === "string") : [];
  } catch {
    return [];
  }
})();

/** Report card order to Rust (for the tray icon: topmost card). */
function reportOrder() {
  invoke("set_order", { ids: order }).catch(() => {});
}
reportOrder();

function saveOrder(ids) {
  order = ids;
  reportOrder();
  try {
    localStorage.setItem(ORDER_KEY, JSON.stringify(ids));
  } catch {
    // Cannot be saved: only applies until restart.
  }
}

/** Sorts by saved order; unknown (new) providers go to the end in their
 *  default order. Leaves the original list unchanged. */
function sortByOrder(providers) {
  const rank = (p) => {
    const i = order.indexOf(p.id);
    return i === -1 ? order.length + providers.indexOf(p) : i;
  };
  return [...providers].sort((a, b) => rank(a) - rank(b));
}

/** Apply the new order of *visible* cards. Hidden providers (e.g. currently
 *  signed out) keep their slots: only the slots of visible ones are reassigned.
 *  Example: [A, B, C], B hidden, C dragged before A -> [C, B, A] (B stays in the middle). */
function saveVisibleOrder(visible) {
  const all = sortByOrder(snapshot.providers).map((p) => p.id);
  const slots = all.flatMap((id, index) => (visible.includes(id) ? [index] : []));
  visible.forEach((id, k) => (all[slots[k]] = id));
  saveOrder(all);
}

document.getElementById("order-reset").addEventListener("click", () => {
  order = [];
  reportOrder();
  try {
    localStorage.removeItem(ORDER_KEY);
  } catch {
    // no matter: already reset in memory
  }
  render();
});

// ---------------------------------------------------------------------------
// Drag & drop in the main view
// ---------------------------------------------------------------------------

// Active drag: the dragged card, the order at drag start, and whether it was
// actually dropped. While `drag` is set, `render()` does not rebuild anything.
let drag = null;

const visibleIds = () =>
  [...cardsEl.querySelectorAll(":scope > .card[data-id]")].map((c) => c.dataset.id);

// A card is only draggable by its header (icon and name). That way clicks on
// collapsible sections like "Claude & GPT" stay normal clicks even if the hand twitches.
cardsEl.addEventListener("pointerdown", (e) => {
  const card = e.target.closest?.(".card[data-id]");
  if (card) card.draggable = cardsEl.classList.contains("sortable") && !!e.target.closest(".card-head");
});

cardsEl.addEventListener("dragstart", (e) => {
  const card = e.target.closest?.(".card[data-id]");
  if (!card?.draggable) {
    e.preventDefault();
    return;
  }
  drag = { card, startOrder: visibleIds(), dropped: false };
  card.classList.add("dragging");
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", card.dataset.id);
});

// Auto-scroll near the edges of the scrollable view to reach faraway slots.
function autoScroll(y) {
  const box = mainView.getBoundingClientRect();
  if (y < box.top + 40) mainView.scrollTop -= 12;
  else if (y > box.bottom - 40) mainView.scrollTop += 12;
}

// Attached to the whole view (not just #cards) so gaps between cards and the
// space at the bottom also act as valid drop targets.
mainView.addEventListener("dragover", (e) => {
  if (!drag) return;
  e.preventDefault(); // allow dropping
  e.dataTransfer.dropEffect = "move";
  autoScroll(e.clientY);
  // Insert before the first card whose midpoint lies below the cursor.
  const others = [...cardsEl.querySelectorAll(":scope > .card[data-id]")].filter((c) => c !== drag.card);
  const next =
    others.find((c) => {
      const box = c.getBoundingClientRect();
      return e.clientY < box.top + box.height / 2;
    }) ?? null;
  // Only move when something changes. `insertBefore(x, null)` appends to the end.
  if (drag.card.nextElementSibling !== next) cardsEl.insertBefore(drag.card, next);
});

mainView.addEventListener("drop", (e) => {
  if (!drag) return;
  e.preventDefault();
  drag.dropped = true;
});

/** End the drag. Only saves on an actual drop with a changed order; otherwise
 *  (Esc, released outside, panel hidden) `render()` restores the previous state.
 *  Safe to call multiple times. */
function finishDrag() {
  if (!drag) return;
  const { card, startOrder, dropped } = drag;
  drag = null;
  card.classList.remove("dragging");
  const now = visibleIds();
  if (dropped && now.join() !== startOrder.join()) saveVisibleOrder(now);
  render();
}

document.addEventListener("dragend", finishDrag);
// When the panel loses focus it hides - then `dragend` may never fire.
// Without this safeguard `render()` would stay blocked permanently.
window.addEventListener("blur", finishDrag);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) finishDrag();
});

// Reject external files/links dragged in: otherwise WebView2 would navigate to
// them and leave ManaTray (Tauri's own file drop handler is disabled for card
// drag & drop, see tauri.conf.json).
window.addEventListener("dragover", (e) => {
  if (drag) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "none";
});
window.addEventListener("drop", (e) => e.preventDefault());
// Bar in brand color, warning color only when little remains.
// Same thresholds as the tray icon (src/tray.rs, `color_for`).
function level(fraction) {
  if (fraction >= 0.2) return "ok";
  if (fraction >= 0.1) return "amber";
  return "red";
}

// Icon per provider: SVG from <svg class="sprite"> in index.html,
// emoji for Hugging Face, otherwise the first letter.
const SVG_NS = "http://www.w3.org/2000/svg";
const SVG_ICONS = new Set([
  "claude", "antigravity", "magnific", "chatgpt",
  "copilot", "zai", "minimax", "kimi", "mistral", "elevenlabs", "deepl",
  "grok", "muse", "opencode", "openrouter", "deepseek",
]);
const TEXT_ICONS = { huggingface: "🤗" };

function renderIcon(target, provider) {
  // By kind, not by ID: all ChatGPT cards share the same icon.
  if (SVG_ICONS.has(provider.kind)) {
    const svg = document.createElementNS(SVG_NS, "svg");
    const use = document.createElementNS(SVG_NS, "use");
    use.setAttribute("href", `#icon-${provider.kind}`);
    svg.append(use);
    target.append(svg);
  } else {
    target.textContent = TEXT_ICONS[provider.kind] ?? provider.display_name.charAt(0);
  }
}

/** Time left until `iso`, split into days, hours, minutes. */
function timeLeft(iso) {
  const seconds = Math.floor((new Date(iso) - Date.now()) / 1000);
  const minutes = Math.floor(seconds / 60);
  return {
    seconds,
    d: Math.floor(minutes / 1440),
    h: Math.floor((minutes % 1440) / 60),
    m: minutes % 60,
  };
}

/** Countdown for the compact view, e.g. "3:15 h". */
function shortReset(iso) {
  const { seconds, d, h, m } = timeLeft(iso);
  if (Number.isNaN(seconds)) return "";
  if (seconds <= 0) return t("short.due");
  if (d > 0) return t("short.days", { d, h });
  if (h > 0) return t("short.hours", { h, mm: String(m).padStart(2, "0") });
  return t("short.minutes", { m: Math.max(m, 1) });
}

// Same logic as `format_reset` in src/model.rs.
function resetText(iso) {
  const { seconds, d, h, m } = timeLeft(iso);
  if (seconds <= 0) return t("reset.due");
  if (d > 0) return t("reset.days", { d, h });
  if (h > 0) return t("reset.hours", { h, m });
  if (m > 0) return t("reset.minutes", { m });
  return t("reset.lessThanMinute");
}

// Time formats matching the current language; recreated on language switch.
let timeFmt, dateTimeFmt;
function makeFormats() {
  const locale = window.manaI18n.locale();
  timeFmt = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" });
  dateTimeFmt = new Intl.DateTimeFormat(locale, {
    weekday: "short", day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit",
  });
}
makeFormats();

function formatReset(iso) {
  const at = new Date(iso);
  // An invalid date would make `format` throw and stop rendering all cards.
  if (Number.isNaN(at.getTime())) return "";
  const sameDay = at.toDateString() === new Date().toDateString();
  return `${resetText(iso)} (${sameDay ? timeFmt.format(at) : dateTimeFmt.format(at)})`;
}

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function renderWindow(w) {
  const box = el("div", "window");
  const row = el("div", "window-row");
  row.append(el("span", "label", w.label));
  const known = w.remaining_fraction !== null;
  const lvl = known ? level(w.remaining_fraction) : null;
  // A fixed amount (prepaid balance, "12.40 USD") replaces percentage and bar.
  const percent = el(
    "span",
    "percent",
    w.amount ?? (known ? `${Math.round(w.remaining_fraction * 100)} %` : t("unknown")),
  );
  if (lvl && lvl !== "ok") percent.classList.add(`level-${lvl}-text`);
  // Only visible in the compact view, which has no line of its own for the reset.
  const short = el("span", "short-reset", w.resets_at ? shortReset(w.resets_at) : "");
  if (w.resets_at) short.dataset.shortReset = w.resets_at;
  row.append(percent, short);

  const bar = el("div", known ? "bar" : "bar unknown");
  if (known) {
    const fill = el("span", `level-${lvl}`);
    fill.style.width = `${(w.remaining_fraction * 100).toFixed(1)}%`;
    bar.append(fill);
  }
  box.append(row);
  if (w.amount) box.classList.add("no-bar");
  else box.append(bar);
  // Extra detail (e.g. "180 of 300 s left") and reset time on one line.
  const info = [w.detail, w.resets_at ? formatReset(w.resets_at) : null].filter(Boolean);
  // Tooltip: everything that is hidden or cut off in the compact view.
  box.dataset.tooltip = `${w.label}: ${percent.textContent}`;
  box.title = [box.dataset.tooltip, info.join(" · ")].filter(Boolean).join("\n");
  if (info.length) {
    const reset = el("div", "reset", info.join(" · "));
    // For refreshCountdowns: store timestamp and detail text to update only the text.
    if (w.resets_at) {
      reset.dataset.resetsAt = w.resets_at;
      reset.dataset.detail = w.detail ?? "";
    }
    box.append(reset);
  }
  return box;
}

/** Usage beyond the included quota (bought credits, pay-as-you-go): its own
 *  line, with a bar if a limit or total is known. */
function renderExtra(extra, inUse) {
  const hasTotal = extra.remaining_fraction !== null;
  const box = renderWindow({
    label: t("extra.label"),
    remaining_fraction: extra.remaining_fraction,
    resets_at: null,
    // No total, so no percentage: show the text in its place.
    amount: hasTotal ? null : extra.detail,
    detail: [
      hasTotal ? extra.detail : null,
      // `active` is null if the provider does not say.
      inUse ? t("extra.inUse") : extra.active === false ? t("extra.blocked") : null,
    ]
      .filter(Boolean)
      .join(" · "),
  });
  box.classList.add("extra");
  box.classList.toggle("in-use", inUse);
  box.classList.toggle("blocked", extra.active === false);
  return box;
}

// Which collapsible sections are open (key "provider:group"). Cards are rebuilt
// on every update; this keeps an opened section open.
const openGroups = new Set();

// Use `index` instead of group name as the key: the name is translated and
// changes on a language switch, while the group's position does not.
function renderCollapsedGroup(providerId, index, name, windows) {
  const key = `${providerId}:${index}`;
  const details = el("details", "group collapsible");
  details.open = openGroups.has(key);
  details.addEventListener("toggle", () => {
    if (details.open) openGroups.add(key);
    else openGroups.delete(key);
  });

  // Show the lowest known value in the header so tight limits are visible even when collapsed.
  const summary = el("summary");
  summary.append(el("span", "group-name", name));
  const known = windows.map((w) => w.remaining_fraction).filter((f) => f !== null);
  if (known.length) {
    const lowest = Math.min(...known);
    const value = el("span", "percent group-summary", `${Math.round(lowest * 100)} %`);
    const lvl = level(lowest);
    if (lvl !== "ok") value.classList.add(`level-${lvl}-text`);
    summary.append(value);
  }
  details.append(summary);
  windows.forEach((w) => details.append(renderWindow(w)));
  return details;
}

function renderCard(p) {
  const card = template.content.firstElementChild.cloneNode(true);
  // Color/icon by kind (all ChatGPT cards green), ordering by unique ID.
  card.classList.add(`brand-${p.kind}`);
  card.dataset.id = p.id;
  renderIcon(card.querySelector(".icon"), p);
  card.querySelector(".name").textContent = p.display_name;
  card.querySelector(".plan").textContent = p.usage?.plan ?? "";

  const errorEl = card.querySelector(".error");
  if (p.error) {
    errorEl.hidden = false;
    errorEl.textContent = p.usage ? t("showingLast", { error: p.error }) : p.error;
    if (p.login) {
      errorEl.append(document.createElement("br"), loginControl(p, true));
    }
  }

  // Group windows by group name (Map preserves insertion order).
  const groups = new Map();
  for (const w of p.usage?.windows ?? []) {
    const key = w.group ?? "";
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(w);
  }
  const groupsEl = card.querySelector(".groups");
  // `entries()` also yields the position (0, 1, …) of each group.
  for (const [index, [name, windows]] of [...groups].entries()) {
    // Groups whose windows are all marked "collapsed" go into a collapsible
    // section (e.g. "Claude & GPT (via Antigravity)").
    if (name && windows.every((w) => w.collapsed)) {
      groupsEl.append(renderCollapsedGroup(p.id, index, name, windows));
      continue;
    }
    const g = el("div", "group");
    if (name) g.append(el("div", "group-name", name));
    windows.forEach((w) => g.append(renderWindow(w)));
    groupsEl.append(g);
  }

  const windows = p.usage?.windows ?? [];
  if (p.usage?.extra) {
    // Same rule as `runs_on_extra` in src/model.rs.
    const inUse = p.usage.extra.active === true && windows.some((w) => w.remaining_fraction !== null && w.remaining_fraction <= 0);
    const g = el("div", "group");
    g.append(renderExtra(p.usage.extra, inUse));
    groupsEl.append(g);
  }
  // A single quota fits on one line with the provider name in the compact view.
  // Not for amounts: there the label says what the money means (balance, spent ...).
  const single = windows.length === 1 && !windows[0].group && !windows[0].amount;
  card.classList.toggle("single", single && !p.usage.extra && !p.error);
  card.classList.toggle("has-values", windows.length > 0);

  const updated = card.querySelector(".updated");
  if (p.updated_at) {
    const source = p.usage?.source ? ` · ${p.usage.source}` : "";
    updated.textContent = t("updated", { time: timeFmt.format(new Date(p.updated_at)) }) + source;
  } else if (!p.error) {
    updated.textContent = t("loading");
  }

  return card;
}

/** Apply platform, language and version from the snapshot (even during a drag). */
function applySnapshotSettings() {
  // Discard stale login errors once the card reports values again - but only
  // values fetched after the failure, so a cancelled sign-in on a card that
  // still works keeps its note until the next successful refresh.
  for (const p of snapshot.providers) {
    const state = loginStates.get(p.id);
    if (p.configured !== true || p.error || state === undefined || state === "starting") continue;
    const failedAt = loginFailedAt.get(p.id) ?? 0;
    if (p.updated_at && Date.parse(p.updated_at) > failedAt) {
      loginStates.delete(p.id);
      loginFailedAt.delete(p.id);
    }
  }
  // Disable shortcut buttons (e.g. "Sign in with Claude Code") while login is running.
  for (const button of document.querySelectorAll("[data-login-for]")) {
    button.disabled = isLoginRunning(button.dataset.loginFor);
  }
  if (window.manaI18n.setContext(snapshot.lang, snapshot.platform)) {
    makeFormats();
    updatePinLabel();
    updateAutostart(); // its note is translated, too
    if (!settingsView.hidden) viewTitle.textContent = t("settings");
    // Re-query "saved / not saved" so it appears in the new language.
    statusChecked.clear();
  }
  for (const radio of languageRadios) radio.checked = radio.value === snapshot.language_setting;
  applyLook(snapshot.look);
  versionEl.textContent = t("version", { version: snapshot.app_version });
}
const versionEl = document.getElementById("version");

/** "#rrggbb" -> "#000000" or "#ffffff", whichever is more readable
 *  (relative luminance per WCAG). Without a color: `undefined` (CSS default applies). */
function textColorOn(hex) {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex ?? "");
  if (!m) return undefined;
  const [r, g, b] = m.slice(1).map((part) => {
    const c = parseInt(part, 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.18 ? "#000000" : "#ffffff";
}

/** Apply system appearance: accent colors as CSS variables, translucency on/off.
 *  (`style.setProperty` is allowed under the strict CSP; inline HTML styles are not.) */
function applyLook(look) {
  const root = document.documentElement;
  const setVar = (name, value) =>
    value ? root.style.setProperty(name, value) : root.style.removeProperty(name);
  setVar("--sys-accent-on-dark", look?.accent_on_dark);
  setVar("--sys-accent-on-light", look?.accent_on_light);
  // Text on accent surfaces: black on light accent colors, white on dark ones.
  setVar("--sys-on-accent-on-dark", textColorOn(look?.accent_on_dark));
  setVar("--sys-on-accent-on-light", textColorOn(look?.accent_on_light));
  root.classList.toggle("translucent", Boolean(look?.translucent));
  window.manaTheme.setTaskbar(look?.taskbar_color, look?.taskbar_light);
}

/** Has the first refresh finished? */
let everRefreshed = false;

function render() {
  if (!snapshot || drag) return;
  // The app starts refreshing right away; every provider then has a value or an error.
  everRefreshed ||= snapshot.providers.some((p) => p.usage || p.error);
  intervalEl.textContent = t("interval", { minutes: snapshot.refresh_minutes });
  refreshBtn.disabled = snapshot.refreshing;
  refreshBtn.classList.toggle("spinning", snapshot.refreshing);

  configErrorEl.hidden = !snapshot.config_error;
  configErrorEl.textContent = snapshot.config_error
    ? t("configError", { error: snapshot.config_error })
    : "";

  for (const card of authCards) {
    // Sign-in cards apply per provider kind (`kind`), not per individual card.
    const kind = card.dataset.provider;
    const ofKind = snapshot.providers.filter((p) => p.kind === kind);
    card.hidden = ofKind.length === 0;
    // Query saved status only for active providers, once after startup.
    if (ofKind.length > 0 && !statusChecked.has(kind)) {
      statusChecked.add(kind);
      statusUpdaters.get(kind)?.();
    }
  }
  renderProviderList();

  // Preserve scroll position, otherwise the panel jumps to the top on every update.
  const scrollTop = mainView.scrollTop;
  const shown = sortByOrder(snapshot.providers).filter(isShownInMain);
  // Dragging only makes sense when there are at least two cards.
  cardsEl.classList.toggle("sortable", shown.length > 1);
  cardsEl.replaceChildren();
  if (snapshot.providers.length === 0) {
    cardsEl.append(el("p", "empty", t("noProviders", { path: snapshot.config_path })));
  } else if (shown.length === 0 && snapshot.platform !== "windows" && !everRefreshed) {
    // macOS and Linux only know after the first refresh which logins exist.
    cardsEl.append(el("p", "empty", t("loading")));
  } else if (shown.length === 0) {
    const empty = el("div", "empty");
    const button = el("button", null, t("openLogins"));
    button.type = "button";
    button.addEventListener("click", () => showSettings(true));
    empty.append(el("p", null, t("noneSignedIn")), button);
    cardsEl.append(empty);
  } else {
    shown.forEach((p) => cardsEl.append(renderCard(p)));
  }
  mainView.scrollTop = scrollTop;
}

refreshBtn.addEventListener("click", () => invoke("refresh_now"));

// Every sign-in card gets the same logic; `provider` tells Rust which secret is meant.
for (const card of authCards) {
  const provider = card.dataset.provider;
  const input = card.querySelector("input");
  const status = card.querySelector(".status");

  // Answers can overtake each other: only the one to the latest question counts.
  let question = 0;
  const updateStatus = async () => {
    const mine = ++question;
    let text;
    try {
      const saved = await invoke("secret_saved", { provider });
      text = saved ? t("auth.saved") : t("auth.notSaved");
    } catch (err) {
      text = String(err);
    }
    if (mine === question) status.textContent = text;
  };

  // Save/Remove only: the quick-action button is not part of this lock.
  const buttons = [...card.querySelectorAll(".save, .clear")];

  // Lock buttons while an action is running: prevents a double-click from saving
  // a second time (with an empty input) and overwriting "saved".
  const runLocked = async (action) => {
    if (buttons.some((b) => b.disabled)) return;
    buttons.forEach((b) => (b.disabled = true));
    input.disabled = true; // text typed now would be lost
    question++; // an older answer must not replace the result of this action
    try {
      await action();
      await updateStatus();
    } catch (err) {
      status.textContent = String(err);
    } finally {
      buttons.forEach((b) => (b.disabled = false));
      input.disabled = false;
    }
  };

  card.querySelector(".save").addEventListener("click", () =>
    runLocked(async () => {
      await invoke("set_secret", { provider, value: input.value });
      input.value = "";
      input.blur();
    }),
  );

  card.querySelector(".clear").addEventListener("click", () =>
    runLocked(() => invoke("clear_secret", { provider })),
  );

  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") card.querySelector(".save").click();
  });
  // Do not call immediately: only `render()` knows whether the provider is active.
  statusUpdaters.set(provider, updateStatus);
}

// Do not leave typed credentials sitting in the window: clear all input fields
// when leaving the sign-in menu or hiding the panel.
function clearSecretInputs() {
  authCards.forEach((card) => (card.querySelector("input").value = ""));
}
document.addEventListener("visibilitychange", () => {
  if (document.hidden) clearSecretInputs();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    // First Esc leaves the sign-in menu; second Esc closes the panel.
    if (!settingsView.hidden) showSettings(false);
    else invoke("hide_panel");
  }
  if (e.key === "F5") { e.preventDefault(); invoke("refresh_now"); }
});

// Disable the browser context menu so the panel feels like a native app,
// except in text fields (right-click -> Paste for API keys).
document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("input, textarea")) e.preventDefault();
});

listen("snapshot", (event) => {
  snapshot = event.payload;
  applySnapshotSettings();
  render();
});

// Periodically recalculate countdowns - only in the main view and only while
// visible. The sign-in menu only changes when a new snapshot arrives.
function refreshCountdowns() {
  if (document.hidden || mainView.hidden) return;
  // Only update countdown texts instead of rebuilding all cards: otherwise clicks
  // on buttons (e.g. "Sign in again") would be lost while they are being replaced.
  for (const reset of cardsEl.querySelectorAll(".reset[data-resets-at]")) {
    const parts = [reset.dataset.detail, formatReset(reset.dataset.resetsAt)].filter(Boolean);
    reset.textContent = parts.join(" · ");
    reset.parentElement.title = `${reset.parentElement.dataset.tooltip}\n${reset.textContent}`;
  }
  for (const short of cardsEl.querySelectorAll("[data-short-reset]")) {
    short.textContent = shortReset(short.dataset.shortReset);
  }
}
setInterval(refreshCountdowns, 30_000);
// Show up-to-date countdowns immediately when the panel opens.
window.addEventListener("focus", refreshCountdowns);

// Fetch initial state. Do not overwrite if a (newer) event has already arrived.
invoke("get_snapshot").then((s) => {
  if (snapshot === null) {
    snapshot = s;
    applySnapshotSettings();
    render();
  }
});
