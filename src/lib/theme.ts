import darkCss from '@/themes/dark.css?raw';
import lightCss from '@/themes/light.css?raw';
import type { Config } from './types';

let applyGeneration = 0;

export function resolveThemeName(configured: string): 'dark' | 'light' {
  if (configured === 'light') return 'light';
  if (configured === 'dark') return 'dark';
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

export function applyTheme(configured: string): void {
  const generation = ++applyGeneration;
  const name = resolveThemeName(configured);
  if (generation !== applyGeneration) return;
  let style = document.getElementById('app-theme') as HTMLStyleElement | null;
  if (!style) {
    style = document.createElement('style');
    style.id = 'app-theme';
    document.head.appendChild(style);
  }
  style.textContent = name === 'light' ? lightCss : darkCss;
  document.documentElement.setAttribute('data-theme', name);
}

export function initTheme(config: Config): void {
  applyTheme(config.theme);
  window.matchMedia('(prefers-color-scheme: light)').addEventListener('change', () => {
    if (config.theme === 'system') applyTheme('system');
  });
}
