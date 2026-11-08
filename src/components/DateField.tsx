import { DatePicker, Input, parseDate } from '@chakra-ui/react';
import { KeyboardEvent, useState } from 'react';
import { LuCalendar } from 'react-icons/lu';
import { fromDateInput } from '@/plan/plan.models';
import {
  DATE_FORMAT_PATTERNS,
  SYSTEM_LOCALE,
  formatDate,
  parseDateText,
  useDateFormat,
} from '@/profile';

interface DateFieldProps {
  /** `YYYY-MM-DD`, or empty for no date */
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
}

/**
 * A day, typed or picked from a calendar, written as the rider's profile says. It goes inside a
 * `Field.Root`, which labels it. What is typed counts on Enter or on leaving the field; what
 * can't be read as a date goes back to the date before.
 *
 * The text field is a plain input because the date picker's own lets through only the system
 * language's separator. The calendar isn't in a portal, as a dialog or drawer around it keeps
 * the focus inside.
 */
export const DateField = ({ value, onChange, disabled }: DateFieldProps) => {
  const dateFormat = useDateFormat();
  /** What is being typed; null: the field shows `value` */
  const [typed, setTyped] = useState<string | null>(null);
  const ms = fromDateInput(value);

  const commit = () => {
    if (typed === null) {
      return;
    }
    setTyped(null);
    const next = typed.trim() === '' ? '' : parseDateText(typed, dateFormat);
    if (next !== null && next !== value) {
      onChange(next);
    }
  };

  const commitOnEnter = (e: KeyboardEvent) => {
    if (e.key === 'Enter') {
      commit();
    }
  };

  return (
    <DatePicker.Root
      locale={SYSTEM_LOCALE}
      startOfWeek={1}
      disabled={disabled}
      value={value === '' ? [] : [parseDate(value)]}
      // It writes each picked date into the input it finds in its control.
      format={(date) => formatDate(new Date(date.year, date.month - 1, date.day), dateFormat)}
      onValueChange={(e) => {
        setTyped(null);
        onChange(e.value[0]?.toString() ?? '');
      }}>
      <DatePicker.Control>
        <Input
          paddingEnd={10}
          disabled={disabled}
          autoComplete="off"
          placeholder={DATE_FORMAT_PATTERNS[dateFormat] ?? formatDate(new Date(), dateFormat)}
          value={typed ?? (ms === null ? '' : formatDate(new Date(ms), dateFormat))}
          onChange={(e) => setTyped(e.currentTarget.value)}
          onBlur={commit}
          onKeyDown={commitOnEnter}
        />
        <DatePicker.IndicatorGroup>
          <DatePicker.Trigger aria-label="Open the calendar">
            <LuCalendar />
          </DatePicker.Trigger>
        </DatePicker.IndicatorGroup>
      </DatePicker.Control>
      <DatePicker.Positioner>
        <DatePicker.Content>
          <DatePicker.View view="day">
            <DatePicker.Header />
            <DatePicker.DayTable />
          </DatePicker.View>
          <DatePicker.View view="month">
            <DatePicker.Header />
            <DatePicker.MonthTable />
          </DatePicker.View>
          <DatePicker.View view="year">
            <DatePicker.Header />
            <DatePicker.YearTable />
          </DatePicker.View>
        </DatePicker.Content>
      </DatePicker.Positioner>
    </DatePicker.Root>
  );
};
