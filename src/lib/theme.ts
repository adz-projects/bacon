import darkCss from '@/themes/dark.css?raw';
import lightCss from '@/themes/light.css?raw';
import modernDarkCss from '@/themes/modern-dark.css?raw';
import modernLightCss from '@/themes/modern-light.css?raw';
import type { Config } from './types';

let applyGeneration = 0;
/// The style last applied, so a system-scheme change keeps it.
let currentStyle: string = 'classic';

export function resolveThemeName(configured: string): 'dark' | 'light' {
  if (configured === 'light') return 'light';
  if (configured === 'dark') return 'dark';
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

export function applyTheme(configured: string, style: string = 'classic'): void {
  const generation = ++applyGeneration;
  const name = resolveThemeName(configured);
  if (generation !== applyGeneration) return;
  currentStyle = style;
  let styleEl = document.getElementById('app-theme') as HTMLStyleElement | null;
  if (!styleEl) {
    styleEl = document.createElement('style');
    styleEl.id = 'app-theme';
    document.head.appendChild(styleEl);
  }
  const modern = style === 'modern';
  styleEl.textContent = modern
    ? name === 'light'
      ? modernLightCss
      : modernDarkCss
    : name === 'light'
      ? lightCss
      : darkCss;
  document.documentElement.setAttribute('data-theme', name);
  document.documentElement.setAttribute('data-theme-style', modern ? 'modern' : 'classic');
}

export function initTheme(config: Config): void {
  applyTheme(config.theme, config.theme_style);
  window.matchMedia('(prefers-color-scheme: light)').addEventListener('change', () => {
    if (config.theme === 'system') applyTheme('system', currentStyle);
  });
}
