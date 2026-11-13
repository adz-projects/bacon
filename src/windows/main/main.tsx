import React from 'react';
import ReactDOM from 'react-dom/client';
import { applyPlatformAttribute } from '@/lib/platform';
import '@/themes/base.css';
import darkCss from '@/themes/dark.css?raw';
import App from './App';

applyPlatformAttribute();

const style = document.createElement('style');
style.id = 'app-theme';
style.textContent = darkCss;
document.head.appendChild(style);

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
