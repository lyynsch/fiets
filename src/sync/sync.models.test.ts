import { describe, expect, it } from 'vitest';
import { accountText, devicesText } from './sync.models';

describe('accountText', () => {
  it('names the provider and whose storage it is', () => {
    expect(accountText({ provider: 'dropbox', accountName: 'lyn@example.com', folder: null })).toBe(
      'Dropbox (lyn@example.com)'
    );
    expect(accountText({ provider: 'oneDrive', accountName: null, folder: null })).toBe('OneDrive');
  });

  it('gives a folder as its path', () => {
    expect(accountText({ provider: 'folder', accountName: null, folder: '/home/lyn/iCloud' })).toBe(
      '/home/lyn/iCloud'
    );
  });
});

describe('devicesText', () => {
  it('counts the other devices', () => {
    expect(devicesText(0)).toMatch(/No other device/);
    expect(devicesText(1)).toBe('1 other device syncs here.');
    expect(devicesText(3)).toBe('3 other devices sync here.');
  });
});
