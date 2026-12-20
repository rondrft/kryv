type Theme = "dark" | "light";

const KEY = "theme";

function initial(): Theme {
  const saved = localStorage.getItem(KEY);
  if (saved === "dark" || saved === "light") return saved;
  return matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

let theme = $state<Theme>(initial());

export function applyTheme() {
  document.documentElement.dataset.theme = theme;
}

export function toggleTheme() {
  theme = theme === "dark" ? "light" : "dark";
  localStorage.setItem(KEY, theme);
  applyTheme();
}
