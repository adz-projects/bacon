// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from 'react';
import Dialog from './Dialog';

function form(autofocusSecond: boolean) {
  return (
    <>
      <input id="first" />
      <input id="second" data-autofocus={autofocusSecond ? true : undefined} />
    </>
  );
}

describe('Dialog focus', () => {
  it('opens on the field marked data-autofocus, else the first', () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    act(() =>
      root.render(
        <Dialog title="T" onClose={() => {}}>
          {form(true)}
        </Dialog>
      )
    );
    expect(document.activeElement?.id).toBe('second');
    act(() => root.unmount());
    const other = createRoot(host);
    act(() =>
      other.render(
        <Dialog title="T" onClose={() => {}}>
          {form(false)}
        </Dialog>
      )
    );
    expect(document.activeElement?.id).toBe('first');
    act(() => other.unmount());
  });

  it('never pulls focus back when the page re-renders it (a new onClose each time)', () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    act(() =>
      root.render(
        <Dialog title="T" onClose={() => {}}>
          {form(false)}
        </Dialog>
      )
    );
    (host.querySelector('#second') as HTMLInputElement).focus();
    act(() =>
      root.render(
        <Dialog title="T" onClose={() => {}}>
          {form(false)}
        </Dialog>
      )
    );
    expect(document.activeElement?.id).toBe('second');
    act(() => root.unmount());
  });
});
