/** `DateFormatDto` in src-tauri/src/ipc/profile.rs */
export type DateFormat =
  | 'system'
  | 'dayMonthYearDots'
  | 'dayMonthYearSlashes'
  | 'monthDayYear'
  | 'yearMonthDay';

/** `WeightUnitDto` in src-tauri/src/ipc/profile.rs */
export type WeightUnit = 'kg' | 'lb';

/** `UserProfile` in src-tauri/src/ipc/profile.rs */
export interface UserProfile {
  /** May be empty */
  name: string;
  /** Always kg, whatever `weightUnit` shows */
  weightKg: number | null;
  /** W */
  ftp: number | null;
  dateFormat: DateFormat;
  weightUnit: WeightUnit;
}

export const EMPTY_PROFILE: UserProfile = {
  name: '',
  weightKg: null,
  ftp: null,
  dateFormat: 'system',
  weightUnit: 'kg',
};

/** In the order the profile page offers them */
export const DATE_FORMATS: DateFormat[] = [
  'system',
  'dayMonthYearDots',
  'dayMonthYearSlashes',
  'monthDayYear',
  'yearMonthDay',
];

/** How each format is written; the system's depends on the language, so it has none. */
export const DATE_FORMAT_PATTERNS: Record<DateFormat, string | undefined> = {
  system: undefined,
  dayMonthYearDots: 'DD.MM.YYYY',
  dayMonthYearSlashes: 'DD/MM/YYYY',
  monthDayYear: 'MM/DD/YYYY',
  yearMonthDay: 'YYYY-MM-DD',
};

/** What the rider picks from. The system's format is shown as an example, as it has no name. */
export const dateFormatLabel = (format: DateFormat, today: Date): string =>
  DATE_FORMAT_PATTERNS[format] ?? `System default (${today.toLocaleDateString()})`;

/** The language `toLocaleDateString()` writes in */
export const SYSTEM_LOCALE = new Intl.DateTimeFormat().resolvedOptions().locale;

export const formatDate = (date: Date, format: DateFormat): string => {
  const day = `${date.getDate()}`.padStart(2, '0');
  const month = `${date.getMonth() + 1}`.padStart(2, '0');
  const year = `${date.getFullYear()}`.padStart(4, '0');
  switch (format) {
    case 'system':
      return date.toLocaleDateString();
    case 'dayMonthYearDots':
      return `${day}.${month}.${year}`;
    case 'dayMonthYearSlashes':
      return `${day}/${month}/${year}`;
    case 'monthDayYear':
      return `${month}/${day}/${year}`;
    case 'yearMonthDay':
      return `${year}-${month}-${day}`;
  }
};

type DatePart = 'day' | 'month' | 'year';

const datePartOrder = (format: DateFormat): DatePart[] => {
  switch (format) {
    case 'system':
      return new Intl.DateTimeFormat()
        .formatToParts()
        .map((part) => part.type)
        .filter((type): type is DatePart => ['day', 'month', 'year'].includes(type));
    case 'dayMonthYearDots':
    case 'dayMonthYearSlashes':
      return ['day', 'month', 'year'];
    case 'monthDayYear':
      return ['month', 'day', 'year'];
    case 'yearMonthDay':
      return ['year', 'month', 'day'];
  }
};

/**
 * The day typed in the format's order of day, month and year, as `YYYY-MM-DD`. Any separator
 * goes, and a leading zero may be left out. Null unless it is a real date with a 4-digit year.
 */
export const parseDateText = (text: string, format: DateFormat): string | null => {
  const numbers = text.match(/\d+/g);
  const order = datePartOrder(format);
  if (numbers?.length !== 3 || order.length !== 3) {
    return null;
  }
  const part = (name: DatePart) => numbers[order.indexOf(name)];
  if (part('year').length !== 4) {
    return null;
  }
  const [year, month, day] = [Number(part('year')), Number(part('month')), Number(part('day'))];
  const date = new Date(year, month - 1, day);
  // A day that doesn't exist, like 31.02., rolls over into another month.
  return date.getMonth() === month - 1 && date.getDate() === day
    ? formatDate(date, 'yearMonthDay')
    : null;
};

/** The time stays as the system writes it: the setting is about dates. */
export const formatDateTime = (date: Date, format: DateFormat): string =>
  `${formatDate(date, format)}, ${date.toLocaleTimeString()}`;

/** A day in a list. The system's format is the short one with the month's name. */
export const formatDayWithWeekday = (date: Date, format: DateFormat): string =>
  format === 'system'
    ? date.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' })
    : `${date.toLocaleDateString(undefined, { weekday: 'short' })} ${formatDate(date, format)}`;

const KG_PER_LB = 0.45359237;

export const WEIGHT_UNIT_LABELS: Record<WeightUnit, string> = { kg: 'kg', lb: 'lbs' };

/** About 1 to 300 kg in either unit */
const WEIGHT_LIMITS: Record<WeightUnit, { min: number; max: number }> = {
  kg: { min: 1, max: 300 },
  lb: { min: 3, max: 660 },
};

export const weightLimits = (unit: WeightUnit) => WEIGHT_LIMITS[unit];

export const FTP_LIMITS = { min: 10, max: 800 };

/** The weight in the unit, to the 0.1 the field steps by */
export const weightInUnit = (weightKg: number, unit: WeightUnit): number => {
  const value = unit === 'kg' ? weightKg : weightKg / KG_PER_LB;
  return Math.round(value * 10) / 10;
};

export const weightToKg = (value: number, unit: WeightUnit): number =>
  unit === 'kg' ? value : value * KG_PER_LB;

export const formatWeight = (weightKg: number, unit: WeightUnit): string =>
  `${weightInUnit(weightKg, unit)} ${WEIGHT_UNIT_LABELS[unit]}`;

/** What a number field's text means: null when left empty, NaN when it isn't a number. */
export const parseOptionalNumber = (text: string): number | null =>
  text.trim() === '' ? null : Number(text);

const rangeError = (text: string, { min, max }: { min: number; max: number }, unit: string) => {
  const value = parseOptionalNumber(text);
  if (value === null || (value >= min && value <= max)) {
    return null;
  }
  return `Enter a value from ${min} to ${max} ${unit}, or leave it empty.`;
};

export const weightError = (text: string, unit: WeightUnit): string | null =>
  rangeError(text, WEIGHT_LIMITS[unit], WEIGHT_UNIT_LABELS[unit]);

export const ftpError = (text: string): string | null => rangeError(text, FTP_LIMITS, 'W');
