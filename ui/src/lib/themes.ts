export const themes = [
  { id: 'midnight-mint', name: 'Midnight mint', description: 'Deep blue surfaces, fresh mint accents.', swatches: ['#0d1524', '#1b2b40', '#83e5c8'] },
  { id: 'graphite', name: 'Graphite', description: 'Quiet charcoal with soft lavender accents.', swatches: ['#18191d', '#2d2f36', '#c4b5fd'] },
  { id: 'warm-light', name: 'Warm light', description: 'Soft paper surfaces, forest green accents.', swatches: ['#f8f6f0', '#eae7de', '#23654e'] },
  { id: 'high-contrast', name: 'High contrast', description: 'Black surfaces, bright text and defined borders.', swatches: ['#000000', '#242424', '#a4ffdb'] },
] as const;

export type ThemeId = typeof themes[number]['id'];
export const defaultTheme: ThemeId = 'midnight-mint';
export const themeStorageKey = 'agent-desk.appearance';

export function resolveTheme(value: unknown): ThemeId {
  return themes.find((theme) => theme.id === value)?.id ?? defaultTheme;
}

export function getSavedTheme(): ThemeId {
  try { return resolveTheme(window.localStorage.getItem(themeStorageKey)); }
  catch { return defaultTheme; }
}

export function applyTheme(value: unknown): ThemeId {
  const theme = resolveTheme(value);
  document.documentElement.dataset.theme = theme;
  return theme;
}

export function setTheme(value: unknown): ThemeId {
  const theme = applyTheme(value);
  // Appearance is a per-browser convenience, never application or credential state.
  try { window.localStorage.setItem(themeStorageKey, theme); } catch { /* Storage may be unavailable. */ }
  return theme;
}
