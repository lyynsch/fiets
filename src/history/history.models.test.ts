import { describe, expect, it } from 'vitest';
import { recoveredRidesNotice } from './history.models';

describe('recoveredRidesNotice', () => {
  it('says nothing without recovered rides', () => {
    expect(recoveredRidesNotice(0)).toBeNull();
  });

  it('names one ride', () => {
    expect(recoveredRidesNotice(1)?.title).toBe('Ride recovered');
  });

  it('counts several rides', () => {
    expect(recoveredRidesNotice(3)?.title).toBe('3 rides recovered');
  });
});
