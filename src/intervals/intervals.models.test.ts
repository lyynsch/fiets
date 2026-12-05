import { describe, expect, it } from 'vitest';
import { RideUpload } from '@/history/history.models';
import { activityUrl, notRunnableText, uploadAction } from './intervals.models';

const upload = (status: RideUpload['status']): RideUpload => ({
  status,
  activityId: null,
  error: null,
});

describe('uploadAction', () => {
  it('offers nothing while not connected', () => {
    expect(uploadAction(null, false)).toBeNull();
    expect(uploadAction(upload('failed'), false)).toBeNull();
  });

  it('uploads a ride never queued and retries a failed one', () => {
    expect(uploadAction(null, true)).toBe('upload');
    expect(uploadAction(upload('failed'), true)).toBe('retry');
  });

  it('leaves a waiting or uploaded ride alone', () => {
    expect(uploadAction(upload('pending'), true)).toBeNull();
    expect(uploadAction(upload('uploaded'), true)).toBeNull();
  });
});

describe('notRunnableText', () => {
  it('says nothing for none and counts the rest', () => {
    expect(notRunnableText(0)).toBeNull();
    expect(notRunnableText(1)).toMatch(/^1 planned ride on intervals.icu has/);
    expect(notRunnableText(3)).toMatch(/^3 planned rides on intervals.icu have/);
  });
});

describe('activityUrl', () => {
  it("is the activity's page", () => {
    expect(activityUrl('i123')).toBe('https://intervals.icu/activities/i123');
  });
});
