import { execFileSync } from 'node:child_process';
import { ROOT } from './backend';

/**
 * Builds the e2e server once before the tests, so they always run the backend as it is in the
 * working tree. Cargo does nothing when it is up to date.
 */
export default function globalSetup(): void {
  execFileSync('cargo', ['build', '-p', 'fiets', '--example', 'fiets-e2e', '--features', 'e2e'], {
    cwd: ROOT,
    stdio: 'inherit',
  });
}
