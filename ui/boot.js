// Runs before the first paint: theme and typeface chosen on this PC.
"use strict";
(() => {
  const root = document.documentElement;
  const theme = localStorage.getItem("digent.theme");
  const dark = theme ? theme === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
  root.dataset.theme = dark ? "dark" : "light";
  const font = localStorage.getItem("digent.font");
  if (font) root.dataset.font = font;
})();
