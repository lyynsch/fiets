import { useEffect, useRef } from 'react';

interface RideKeys {
  /** ↑ or + : 1, ↓ or − : -1 */
  onStep: (steps: number) => void;
  /** Space */
  onTogglePause: () => void;
}

/** Whether a key press belongs to a field or a button the rider is typing in or has focused */
const isForAnElement = (target: EventTarget | null): boolean =>
  target instanceof HTMLElement &&
  (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT', 'BUTTON'].includes(target.tagName));

/**
 * The ride screen's keys, while it is shown: the intensity with ↑/↓ (or +/−), held down
 * repeating, and pause or resume with Space, once per press. Not while typing in a field, and
 * Space not on a focused button, which presses that button instead.
 */
export const useRideKeys = ({ onStep, onTogglePause }: RideKeys) => {
  const handlers = useRef({ onStep, onTogglePause });
  useEffect(() => {
    handlers.current = { onStep, onTogglePause };
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) {
        return;
      }
      const forAnElement = isForAnElement(event.target);
      switch (event.key) {
        case 'ArrowUp':
        case '+':
        case '=':
          if (forAnElement && !(event.target instanceof HTMLButtonElement)) return;
          event.preventDefault();
          handlers.current.onStep(1);
          break;
        case 'ArrowDown':
        case '-':
          if (forAnElement && !(event.target instanceof HTMLButtonElement)) return;
          event.preventDefault();
          handlers.current.onStep(-1);
          break;
        case ' ':
          if (forAnElement || event.repeat) return;
          event.preventDefault();
          handlers.current.onTogglePause();
          break;
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);
};
