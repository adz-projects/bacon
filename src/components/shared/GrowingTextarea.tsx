import { forwardRef, useImperativeHandle, useLayoutEffect, useRef } from 'react';

/** Size a textarea to its content, at most `maxLines` lines tall. */
export function fitToLines(el: HTMLTextAreaElement, maxLines: number) {
  const style = getComputedStyle(el);
  const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.4;
  const extra =
    parseFloat(style.paddingTop) +
    parseFloat(style.paddingBottom) +
    parseFloat(style.borderTopWidth) +
    parseFloat(style.borderBottomWidth);
  el.style.height = 'auto';
  const max = line * maxLines + extra;
  const wanted =
    el.scrollHeight + parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
  el.style.height = `${Math.min(wanted, max)}px`;
  el.style.overflowY = wanted > max ? 'auto' : 'hidden';
}

interface GrowingTextareaProps extends Omit<
  React.TextareaHTMLAttributes<HTMLTextAreaElement>,
  'onChange' | 'value'
> {
  value: string;
  onValueChange: (value: string) => void;
  /** Enter sends (Shift+Enter starts a new line). */
  onSubmit: () => void;
  maxLines?: number;
}

/** A one-line chat box that grows downward as the question wraps, instead of
    the text running off its right edge. Enter sends; Shift+Enter breaks. */
const GrowingTextarea = forwardRef<HTMLTextAreaElement, GrowingTextareaProps>(
  function GrowingTextarea({ value, onValueChange, onSubmit, maxLines = 8, ...rest }, ref) {
    const inner = useRef<HTMLTextAreaElement>(null);
    useImperativeHandle(ref, () => inner.current!);
    useLayoutEffect(() => {
      if (inner.current) fitToLines(inner.current, maxLines);
    }, [value, maxLines]);
    return (
      <textarea
        {...rest}
        ref={inner}
        rows={1}
        className={`growing-textarea${rest.className ? ` ${rest.className}` : ''}`}
        value={value}
        onChange={(e) => onValueChange(e.target.value)}
        onKeyDown={(e) => {
          rest.onKeyDown?.(e);
          if (e.defaultPrevented) return;
          if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            onSubmit();
          }
        }}
      />
    );
  }
);

export default GrowingTextarea;
