import { useEffect, useRef } from 'react';

interface RideKeys {
  /** ↑ or + : 1, ↓ or − : -1 */
  onStep: (steps: number) => void;
  /** Shift + ↑: 1, Shift + ↓: -1 */
  onStepInterval: (steps: number) => void;
  /** N */
  onSkip: () => void;
  /** X */
  onExtend: () => void;
  /** H */
  onToggleHold: () => void;
  /** R */
  onRepeat: () => void;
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
 * current interval with Shift and ↑/↓, held down repeating, and once per press: the next interval
 * with N, more of this one with X, holding it with H, once more with R, ERG off and on with E,
 * pause or resume with Space. Not while a dialog is open or while typing in a field, and Space
 * not on a focused button, which presses that button instead.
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
      const once = (action: () => void) => {
        if (forAField || event.repeat) return;
        event.preventDefault();
        action();
      };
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
          once(handlers.current.onSkip);
          break;
        case 'x':
        case 'X':
          once(handlers.current.onExtend);
          break;
        case 'h':
        case 'H':
          once(handlers.current.onToggleHold);
          break;
        case 'r':
        case 'R':
          once(handlers.current.onRepeat);
          break;
        case 'e':
        case 'E':
          once(handlers.current.onToggleErg);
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
