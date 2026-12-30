// Browser shim for Tauri: runs the real panel (ui/...) with fabricated sample data,
// e.g. for the README screenshots. No real accounts.
//
// URL query parameters: ?lang=de|en&theme=dark|light|taskbar&taskbar=%23hex&view=main|settings|compact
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
    detail: null, amount: null, collapsed: false, ...extra,
  });
  const de = lang === "de";
  const h5 = de ? "5 Stunden" : "5 hours";
  const week = de ? "Woche" : "Week";
  const compact = params.get("view") === "compact";
  const card = (id, name, plan, source, windows, extra = null) => ({
    id, kind: id, display_name: name, login: ["claude", "chatgpt", "antigravity"].includes(id),
    login_running: false, configured: true, error: null,
    updated_at: new Date(Date.now() - 2 * 60_000).toISOString(),
    usage: { plan, source, windows, extra },
  });

  const snapshot = {
    platform: "windows",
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
      // Only in the compact view, to show how much fits there.
      ...(compact ? [
        card("kimi", "Kimi Code", null, "Kimi Code API", [win(h5, 0, 1.7), win(week, 0.36, 88)],
          { active: true, remaining_fraction: 0.62, detail: de ? "12,40 USD von 20,00 USD übrig" : "12.40 USD of 20.00 USD left" }),
        card("opencode", "OpenCode Go", null, "OpenCode API", [win(h5, 0.7, 4.1), win(week, 0.12, 33), win(de ? "Monat" : "Month", 0.5, 290)]),
        card("openrouter", "OpenRouter", null, "OpenRouter API", [
          win(de ? "Guthaben" : "Balance", null, null, { amount: de ? "18,20 USD" : "18.20 USD" }),
        ]),
      ] : []),
    ],
    refresh_minutes: 5, refreshing: false,
    config_path: "%APPDATA%\\ManaTray\\config.toml", config_error: null,
    lang, language_setting: "auto", app_version: "0.2.0",
    look: {
      accent_on_dark: "#9ec9ff", accent_on_light: "#2b5fb8", translucent: false,
      taskbar_color: theme === "taskbar" ? taskbarColor : (theme === "light" ? "#eeeeee" : "#1c1c1c"),
      taskbar_light: theme === "light",
    },
  };
  // Unconfigured providers for the login list in settings.
  for (const [id, name] of [
    ["magnific", "Magnific"], ["zai", "z.ai"], ["minimax", "MiniMax"], ["kimi", "Kimi Code"], ["mistral", "Mistral"], ["elevenlabs", "ElevenLabs"],
    ["grok", "Grok"], ["muse", "Muse Code"], ["opencode", "OpenCode Go"], ["openrouter", "OpenRouter"], ["deepseek", "DeepSeek"],
  ]) {
    if (snapshot.providers.some((p) => p.id === id)) continue;
    snapshot.providers.push({ id, kind: id, display_name: name, login: false, login_running: false, configured: false, error: null, updated_at: null, usage: null });
  }

  const answers = {
    get_snapshot: () => snapshot,
    get_pinned: () => false,
    get_compact: () => compact,
    get_autostart: () => ({ enabled: true, available: true }),
    secret_saved: () => false,
  };
  window.__TAURI__ = {
    core: { invoke: async (cmd) => (answers[cmd] ? answers[cmd]() : null) },
    event: { listen: async () => () => {} },
  };

  // Headless browsers enforce a minimum viewport width: force the panel to the
  // app's default size; the screenshot is cropped to this size afterwards
  // (sizes as in make-readme-images.ps1).
  const fix = document.createElement("style");
  const [width, height] = compact ? [340, 440] : [380, 600];
  fix.textContent = `html, body { width: ${width}px !important; height: ${height}px !important; }`;
  document.head.append(fix);

  // Open settings once the panel has loaded.
  if (params.get("view") === "settings") {
    addEventListener("load", () => setTimeout(() => document.getElementById("settings-toggle")?.click(), 50));
  }
})();
