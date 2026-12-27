/**
 * What Tauri's webview gives the frontend (`window.__TAURI_INTERNALS__`), over HTTP to the e2e
 * server instead: every command goes to the real backend at `backend`, and the events it emits
 * come back by polling. Only what the OS would do is answered here: the file dialog and opening
 * a link call functions the test exposes (`fixtures.ts`), and the log plugin is dropped.
 *
 * Runs in the page before the app (`page.addInitScript`), so it can use nothing from outside
 * its body.
 */
export function installTauriShim(backend: string): void {
  interface Listener {
    event: string;
    handler: number;
  }
  interface BackendEvent {
    seq: number;
    event: string;
    payload: unknown;
  }
  type Callback = (response: unknown) => void;
  type Args = Record<string, unknown>;
  type Exposed = (args: Args) => Promise<unknown>;

  const POLL_MS = 50;
  const callbacks = new Map<number, Callback>();
  const listeners = new Map<number, Listener>();
  let nextId = 1;
  const page = window as unknown as Record<string, unknown>;

  const exposed = (name: string): Exposed => {
    const fn = page[name];
    if (typeof fn !== 'function') {
      throw new Error(`The test didn't expose ${name}`);
    }
    return fn as Exposed;
  };

  const invoke = async (cmd: string, args: Args = {}): Promise<unknown> => {
    switch (cmd) {
      case 'plugin:event|listen': {
        const id = nextId++;
        listeners.set(id, { event: String(args.event), handler: Number(args.handler) });
        return id;
      }
      case 'plugin:event|unlisten':
        listeners.delete(Number(args.eventId));
        return null;
      case 'plugin:dialog|open':
      case 'plugin:dialog|save':
        return exposed('__e2eOpenFileDialog')(args);
      case 'plugin:shell|open':
        return exposed('__e2eOpenUrl')(args);
    }
    if (cmd.startsWith('plugin:log|')) {
      return null;
    }
    // A text body, so the browser sends it without asking the server first (no CORS preflight).
    const response = await fetch(`${backend}/invoke`, {
      method: 'POST',
      body: JSON.stringify({ cmd, args }),
    });
    const body = (await response.json()) as { ok: unknown } | { err: unknown };
    if ('err' in body) {
      throw body.err;
    }
    return body.ok;
  };

  let after = 0;
  const poll = async () => {
    try {
      const response = await fetch(`${backend}/events?after=${after}`);
      const events = (await response.json()) as BackendEvent[];
      for (const { seq, event, payload } of events) {
        after = seq;
        for (const [id, listener] of listeners) {
          if (listener.event === event) {
            callbacks.get(listener.handler)?.({ event, id, payload });
          }
        }
      }
    } catch {
      // The backend is gone at the end of a test.
    }
    setTimeout(poll, POLL_MS);
  };

  page.__TAURI_INTERNALS__ = {
    invoke,
    transformCallback: (callback: Callback, once = false) => {
      const id = nextId++;
      callbacks.set(id, (response) => {
        if (once) {
          callbacks.delete(id);
        }
        callback(response);
      });
      return id;
    },
    convertFileSrc: (filePath: string) => filePath,
    metadata: {
      currentWindow: { label: 'main' },
      currentWebview: { windowLabel: 'main', label: 'main' },
    },
  };
  page.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: (_event: string, id: number) => listeners.delete(id),
  };
  page.isTauri = true;
  void poll();
}
