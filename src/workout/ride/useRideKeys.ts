import { useEffect, useRef } from 'react';

interface RideKeys {
  /** ↑ or + : 1, ↓ or − : -1 */
  onStep: (steps: number) => void;
  /** Shift + ↑: 1, Shift + ↓: -1 */
  onStepInterval: (steps: number) => void;
  /** N */
  onSkip: () => void;
  /** E */
  onToggleErg: () => void;
  /** Space */
  onTogglePause: () => void;
}

/** Whether a key press belongs to a field or a button the rider is typing in or has focused */
const isForAnElement = (target: EventTarget | null): boolean =>
  target instanceof HTMLElement &&
  (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT', 'BUTTON'].includes(target.tagName));

/** Whether a dialog is over the ride screen (quitting while riding), which has the keys then */
const isDialogOpen = (): boolean =>
  document.querySelector(
    '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]'
  ) !== null;

/**
 * The ride screen's keys, while it is shown: the intensity with ↑/↓ (or +/−) and only the
 * current interval with Shift and ↑/↓, held down repeating, the next interval with N, ERG off
 * and on with E and pause or resume with Space, once per press. Not while a dialog is open or
 * while typing in a field, and Space not on a focused button, which presses that button instead.
 */
export const useRideKeys = (keys: RideKeys) => {
  const handlers = useRef(keys);
  useEffect(() => {
    handlers.current = keys;
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey || isDialogOpen()) {
        return;
      }
      const forAnElement = isForAnElement(event.target);
      const forAField = forAnElement && !(event.target instanceof HTMLButtonElement);
      const stepBy = (steps: number) => {
        // Shift only with the arrows: + is Shift and = on many keyboards.
        const interval = event.shiftKey && event.key.startsWith('Arrow');
        (interval ? handlers.current.onStepInterval : handlers.current.onStep)(steps);
      };
      switch (event.key) {
        case 'ArrowUp':
        case '+':
        case '=':
          if (forAField) return;
          event.preventDefault();
          stepBy(1);
          break;
        case 'ArrowDown':
        case '-':
          if (forAField) return;
          event.preventDefault();
          stepBy(-1);
          break;
        case 'n':
        case 'N':
          if (forAField || event.repeat) return;
          event.preventDefault();
          handlers.current.onSkip();
          break;
        case 'e':
        case 'E':
          if (forAField || event.repeat) return;
          event.preventDefault();
          handlers.current.onToggleErg();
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
