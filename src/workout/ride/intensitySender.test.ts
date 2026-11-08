import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createIntensitySender, IntensitySenderOptions } from './intensitySender';

/** A backend whose answers the test gives, one request at a time */
const backend = () => {
  const sent: number[] = [];
  const answers: Array<{ resolve: () => void; reject: (e: unknown) => void }> = [];
  const send = (percent: number) =>
    new Promise<void>((resolve, reject) => {
      sent.push(percent);
      answers.push({ resolve, reject });
    });
  return { sent, answers, send };
};

const sender = (send: IntensitySenderOptions['send']) => {
  const errors: unknown[] = [];
  const pending: boolean[] = [];
  const instance = createIntensitySender({
    send,
    onError: (e) => errors.push(e),
    onPendingChange: (p) => pending.push(p),
  });
  return { instance, errors, pending };
};

describe('createIntensitySender', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('sends the latest of quick taps once they stop', async () => {
    const { sent, send } = backend();
    const { instance } = sender(send);

    instance.set(101);
    vi.advanceTimersByTime(100);
    instance.set(102);
    vi.advanceTimersByTime(100);
    instance.set(103);
    vi.advanceTimersByTime(399);
    expect(sent).toEqual([]);

    vi.advanceTimersByTime(1);
    expect(sent).toEqual([103]);
  });

  it('sends at least once a second while the taps go on', () => {
    const { sent, answers, send } = backend();
    const { instance } = sender(send);

    for (let ms = 0; ms < 1_000; ms += 200) {
      instance.set(100 + ms / 200);
      vi.advanceTimersByTime(200);
    }

    expect(sent).toEqual([104]);
    answers[0].resolve();
  });

  it('sends one request at a time, then only the latest value set meanwhile', async () => {
    const { sent, answers, send } = backend();
    const { instance } = sender(send);
    instance.set(101);
    vi.advanceTimersByTime(400);

    instance.set(102);
    instance.set(103);
    vi.advanceTimersByTime(2_000);
    expect(sent).toEqual([101]);

    answers[0].resolve();
    await vi.runAllTimersAsync();
    expect(sent).toEqual([101, 103]);
  });

  it('is pending from the first tap until the last value is answered', async () => {
    const { answers, send } = backend();
    const { instance, pending } = sender(send);

    instance.set(101);
    instance.set(102);
    expect(pending).toEqual([true]);
    vi.advanceTimersByTime(400);
    answers[0].resolve();
    await vi.runAllTimersAsync();

    expect(pending).toEqual([true, false]);
  });

  it('reports a failed send and is no longer pending', async () => {
    const { answers, send } = backend();
    const { instance, errors, pending } = sender(send);
    instance.set(101);
    vi.advanceTimersByTime(400);

    answers[0].reject({ kind: 'workout', message: 'No workout is running.' });
    await vi.runAllTimersAsync();

    expect(errors).toEqual([{ kind: 'workout', message: 'No workout is running.' }]);
    expect(pending).toEqual([true, false]);
  });

  it('sends nothing after it is disposed', () => {
    const { sent, send } = backend();
    const { instance } = sender(send);
    instance.set(101);

    instance.dispose();
    instance.set(102);
    vi.advanceTimersByTime(2_000);

    expect(sent).toEqual([]);
  });
});
