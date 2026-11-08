import { describe, expect, it } from 'vitest';
import {
  DateFormat,
  formatDate,
  formatDayWithWeekday,
  formatWeight,
  ftpError,
  parseDateText,
  parseOptionalNumber,
  weightError,
  weightInUnit,
  weightToKg,
} from './profile.models';

const DAY = new Date(2026, 2, 5);

describe('formatDate', () => {
  it.each<[DateFormat, string]>([
    ['dayMonthYearDots', '05.03.2026'],
    ['dayMonthYearSlashes', '05/03/2026'],
    ['monthDayYear', '03/05/2026'],
    ['yearMonthDay', '2026-03-05'],
  ])('writes %s', (format, expected) => {
    expect(formatDate(DAY, format)).toBe(expected);
  });

  it('leaves the system format to the system', () => {
    expect(formatDate(DAY, 'system')).toBe(DAY.toLocaleDateString());
  });
});

describe('parseDateText', () => {
  it.each<[DateFormat, string]>([
    ['dayMonthYearDots', '5.3.2026'],
    ['dayMonthYearSlashes', '05/03/2026'],
    ['monthDayYear', '3/5/2026'],
    ['yearMonthDay', '2026-03-05'],
  ])('reads %s in its order', (format, text) => {
    expect(parseDateText(text, format)).toBe('2026-03-05');
  });

  it.each<DateFormat>([
    'system',
    'dayMonthYearDots',
    'dayMonthYearSlashes',
    'monthDayYear',
    'yearMonthDay',
  ])('reads back what %s writes', (format) => {
    expect(parseDateText(formatDate(DAY, format), format)).toBe('2026-03-05');
  });

  it('refuses what is not a whole, real date', () => {
    expect(parseDateText('31.02.2026', 'dayMonthYearDots')).toBeNull();
    expect(parseDateText('12.13.2026', 'dayMonthYearDots')).toBeNull();
    expect(parseDateText('05.03', 'dayMonthYearDots')).toBeNull();
    expect(parseDateText('05.03.26', 'dayMonthYearDots')).toBeNull();
    expect(parseDateText('', 'dayMonthYearDots')).toBeNull();
  });
});

describe('formatDayWithWeekday', () => {
  it('puts the weekday before the chosen format', () => {
    const weekday = DAY.toLocaleDateString(undefined, { weekday: 'short' });

    expect(formatDayWithWeekday(DAY, 'yearMonthDay')).toBe(`${weekday} 2026-03-05`);
  });
});

describe('the weight', () => {
  it('is shown in the chosen unit', () => {
    expect(formatWeight(64.5, 'kg')).toBe('64.5 kg');
    expect(formatWeight(64.5, 'lb')).toBe('142.2 lbs');
  });

  it('is kept in kg whichever unit it was entered in', () => {
    expect(weightToKg(64.5, 'kg')).toBe(64.5);
    expect(weightToKg(150, 'lb')).toBeCloseTo(68.039, 3);
  });

  it('comes back as entered in lbs', () => {
    expect(weightInUnit(weightToKg(142.2, 'lb'), 'lb')).toBe(142.2);
  });
});

describe('the number fields', () => {
  it('read empty as left out', () => {
    expect(parseOptionalNumber('  ')).toBeNull();
    expect(weightError('', 'kg')).toBeNull();
    expect(ftpError('')).toBeNull();
  });

  it('check the weight against the unit', () => {
    expect(weightError('400', 'kg')).toMatch('1 to 300 kg');
    expect(weightError('400', 'lb')).toBeNull();
    expect(weightError('700', 'lb')).toMatch('3 to 660 lbs');
  });

  it('refuse what is not a number', () => {
    expect(ftpError('-')).toMatch('10 to 800 W');
  });
});
