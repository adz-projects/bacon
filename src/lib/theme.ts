import cliDarkCss from '@/themes/cli-dark.css?raw';
import cliLightCss from '@/themes/cli-light.css?raw';
import darkCss from '@/themes/dark.css?raw';
import lightCss from '@/themes/light.css?raw';
import modernDarkCss from '@/themes/modern-dark.css?raw';
import modernLightCss from '@/themes/modern-light.css?raw';
import type { Config } from './types';

let applyGeneration = 0;
/// The theme and style last applied, so a system-scheme change keeps both.
let currentTheme: string = 'dark';
let currentStyle: string = 'classic';
let systemListenerInstalled = false;

export type ThemeStyle = 'classic' | 'modern' | 'cli';

export function resolveThemeStyle(style: string): ThemeStyle {
  if (style === 'modern') return 'modern';
  if (style === 'cli') return 'cli';
  return 'classic';
}

export function resolveThemeName(configured: string): 'dark' | 'light' {
  if (configured === 'light') return 'light';
  if (configured === 'dark') return 'dark';
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

function ensureSystemListener(): void {
  if (systemListenerInstalled || typeof window === 'undefined' || !window.matchMedia) return;
  systemListenerInstalled = true;
  window.matchMedia('(prefers-color-scheme: light)').addEventListener('change', () => {
    if (currentTheme === 'system') applyTheme('system', currentStyle);
  });
}

export function applyTheme(configured: string, style: string = 'classic'): void {
  const generation = ++applyGeneration;
  const name = resolveThemeName(configured);
  if (generation !== applyGeneration) return;
  currentTheme = configured;
  currentStyle = style;
  ensureSystemListener();
  let styleEl = document.getElementById('app-theme') as HTMLStyleElement | null;
  if (!styleEl) {
    styleEl = document.createElement('style');
    styleEl.id = 'app-theme';
    document.head.appendChild(styleEl);
  }
  const resolved = resolveThemeStyle(style);
  const sheets: Record<ThemeStyle, { dark: string; light: string }> = {
    classic: { dark: darkCss, light: lightCss },
    modern: { dark: modernDarkCss, light: modernLightCss },
    cli: { dark: cliDarkCss, light: cliLightCss },
  };
  styleEl.textContent = sheets[resolved][name];
  document.documentElement.setAttribute('data-theme', name);
  document.documentElement.setAttribute('data-theme-style', resolved);
}

export function initTheme(config: Config): void {
  applyTheme(config.theme, config.theme_style);
}
