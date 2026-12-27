import { describe, expect, it } from 'vitest';
import { exportFileName, exportNotice } from './export.models';

describe('exportFileName', () => {
  it('has the local day', () => {
    expect(exportFileName(new Date(2026, 0, 5, 23, 59))).toBe('fiets-export-2026-01-05.zip');
  });
});

describe('exportNotice', () => {
  it('counts what was written', () => {
    expect(exportNotice({ workouts: 1, plans: 0, rides: 2, unreadable: 0 })).toEqual({
      type: 'success',
      title: 'Your data was exported',
      description: '1 workout, 0 plans and 2 rides.',
    });
  });

  it('warns about what was left out', () => {
    const notice = exportNotice({ workouts: 3, plans: 1, rides: 2, unreadable: 1 });

    expect(notice.type).toBe('warning');
    expect(notice.description).toContain("1 of the workouts and recordings couldn't be read");
  });
});
