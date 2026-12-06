import { ChildProcess, spawn } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';

/** The repository's root */
export const ROOT = path.resolve(import.meta.dirname, '../..');

/** The e2e server, built by `globalSetup.ts` */
export const SERVER_BINARY = path.join(ROOT, 'target', 'debug', 'examples', 'fiets-e2e');

const READY_TIMEOUT_MS = 15_000;

/**
 * One test's backend: the app's real commands and a database of its own, in a `fiets-e2e`
 * process (src-tauri/src/e2e.rs). Only the OS's file dialog and browser are left out; the
 * shim in the page answers those.
 */
export class Backend {
  private constructor(
    /** Where the page sends its `invoke`s, http://127.0.0.1:<port> */
    readonly url: string,
    private readonly process: ChildProcess,
    private readonly folder: string,
    private readonly output: string[]
  ) {}

  /** Starts a backend on a free port with an empty database, once it answers. */
  static async start(): Promise<Backend> {
    const folder = await mkdtemp(path.join(tmpdir(), 'fiets-e2e-'));
    const port = await freePort();
    const child = spawn(SERVER_BINARY, [String(port), path.join(folder, 'fiets.db')], {
      env: { ...process.env, RUST_LOG: process.env.RUST_LOG ?? 'info' },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    const output: string[] = [];
    child.stdout?.on('data', (chunk: Buffer) => output.push(chunk.toString()));
    child.stderr?.on('data', (chunk: Buffer) => output.push(chunk.toString()));
    const backend = new Backend(`http://127.0.0.1:${port}`, child, folder, output);
    await backend.waitUntilReady();
    return backend;
  }

  /**
   * Runs a command as the page would, for a test to set things up or to check what the
   * backend has. Rejects with the command's error.
   */
  async invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
    const response = await fetch(`${this.url}/invoke`, {
      method: 'POST',
      body: JSON.stringify({ cmd, args }),
    });
    const body = (await response.json()) as { ok: T } | { err: unknown };
    if ('err' in body) {
      throw new Error(`${cmd} failed: ${JSON.stringify(body.err)}`);
    }
    return body.ok;
  }

  /** What the server logged, for a failed test's report */
  log(): string {
    return this.output.join('');
  }

  async stop(): Promise<void> {
    if (this.process.exitCode === null) {
      const exited = new Promise((resolve) => this.process.once('exit', resolve));
      this.process.kill();
      await exited;
    }
    await rm(this.folder, { recursive: true, force: true });
  }

  private async waitUntilReady(): Promise<void> {
    const deadline = Date.now() + READY_TIMEOUT_MS;
    while (Date.now() < deadline) {
      if (this.process.exitCode !== null) {
        throw new Error(`fiets-e2e exited (${this.process.exitCode}):\n${this.log()}`);
      }
      try {
        const response = await fetch(`${this.url}/health`);
        if (response.ok) {
          return;
        }
      } catch {
        // Not listening yet.
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    await this.stop();
    throw new Error(`fiets-e2e didn't get ready in ${READY_TIMEOUT_MS} ms:\n${this.log()}`);
  }
}

/** A port nothing listens on right now */
const freePort = () =>
  new Promise<number>((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      const port = typeof address === 'object' && address !== null ? address.port : 0;
      server.close(() => resolve(port));
    });
  });
