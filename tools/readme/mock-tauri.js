// Browser shim for Tauri: runs the real panel (ui/...) with fabricated sample data,
// e.g. for the README screenshots. No real accounts.
//
// URL query parameters: ?lang=de|en&theme=dark|light|taskbar&taskbar=%23hex&view=main|settings
(() => {
  const params = new URLSearchParams(location.search);
  const lang = params.get("lang") === "en" ? "en" : "de";
  const theme = params.get("theme") ?? "dark";
  const taskbarColor = params.get("taskbar") ?? "#3b2a6b";

  // theme.js reads the selection from localStorage, so set it beforehand.
  try {
    if (theme === "light" || theme === "dark") localStorage.setItem("manatray.theme", theme);
    else localStorage.removeItem("manatray.theme");
    localStorage.removeItem("manatray.order");
  } catch {}

  const inHours = (h) => new Date(Date.now() + h * 3600_000).toISOString();
  const win = (label, remaining, resetHours, extra = {}) => ({
    group: null, label, remaining_fraction: remaining,
    resets_at: resetHours == null ? null : inHours(resetHours),
    detail: null, collapsed: false, ...extra,
  });
  const de = lang === "de";
  const h5 = de ? "5 Stunden" : "5 hours";
  const week = de ? "Woche" : "Week";
  const card = (id, name, plan, source, windows) => ({
    id, kind: id, display_name: name, login: ["claude", "chatgpt", "antigravity"].includes(id),
    login_running: false, configured: true, error: null,
    updated_at: new Date(Date.now() - 2 * 60_000).toISOString(),
    usage: { plan, source, windows },
  });

  const snapshot = {
    providers: [
      card("claude", "Claude", "Pro", "OAuth (Claude Code)", [win(h5, 0.62, 2.4), win(week, 0.41, 75)]),
      card("chatgpt", "ChatGPT", "Plus", de ? "Codex-Anmeldung" : "Codex login", [win(h5, 0.88, 3.1), win(week, 0.74, 140)]),
      card("antigravity", "Antigravity", null, "agy /usage", [
        win(h5, 0.95, 1.2, { group: "Gemini Models" }),
        win(week, 0.8, 120, { group: "Gemini Models" }),
        win(h5, 0.15, 3.5, { group: de ? "Claude & GPT (über Antigravity)" : "Claude & GPT (via Antigravity)", collapsed: true }),
        win(week, 0.55, 150, { group: de ? "Claude & GPT (über Antigravity)" : "Claude & GPT (via Antigravity)", collapsed: true }),
      ]),
      card("copilot", "GitHub Copilot", "Pro", "GitHub Billing API", [
        win(de ? "AI-Credits (Monat)" : "AI credits (month)", 0.7, 260, { detail: de ? "450 von 1.500 verbraucht" : "450 of 1,500 used" }),
      ]),
      card("huggingface", "Hugging Face", "Free", "Hub API", [
        win("ZeroGPU (24 h)", 0.96, 18, { detail: de ? "288 von 300 s übrig" : "288 of 300 s left" }),
      ]),
      card("deepl", "DeepL", "Free", "DeepL API", [
        win(de ? "Zeichen" : "Characters", 0.83, null, { detail: de ? "415.000 von 500.000 Zeichen übrig" : "415,000 of 500,000 characters left" }),
      ]),
    ],
    refresh_minutes: 5, refreshing: false,
    config_path: "%APPDATA%\\ManaTray\\config.toml", config_error: null,
    lang, language_setting: "auto", app_version: "0.1.0",
    look: {
      accent_on_dark: "#9ec9ff", accent_on_light: "#2b5fb8", translucent: false,
      taskbar_color: theme === "taskbar" ? taskbarColor : (theme === "light" ? "#eeeeee" : "#1c1c1c"),
      taskbar_light: theme === "light",
    },
  };
  // Unconfigured providers for the login list in settings.
  for (const [id, name] of [["magnific", "Magnific"], ["zai", "z.ai"], ["minimax", "MiniMax"], ["kimi", "Kimi Code"], ["mistral", "Mistral"], ["elevenlabs", "ElevenLabs"]]) {
    snapshot.providers.push({ id, kind: id, display_name: name, login: false, login_running: false, configured: false, error: null, updated_at: null, usage: null });
  }

  const answers = {
    get_snapshot: () => snapshot,
    get_pinned: () => false,
    secret_saved: () => false,
  };
  window.__TAURI__ = {
    core: { invoke: async (cmd) => (answers[cmd] ? answers[cmd]() : null) },
    event: { listen: async () => () => {} },
  };

  // Headless browsers enforce a minimum viewport width: force the panel to the
  // app's fixed size (380 x 600); the screenshot is cropped to this size afterwards.
  const fix = document.createElement("style");
  fix.textContent = "html, body { width: 380px !important; height: 600px !important; }";
  document.head.append(fix);

  // Open settings once the panel has loaded.
  if (params.get("view") === "settings") {
    addEventListener("load", () => setTimeout(() => document.getElementById("settings-toggle")?.click(), 50));
  }
})();
