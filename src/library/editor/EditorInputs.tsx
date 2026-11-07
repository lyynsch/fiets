import { Field, Input, InputGroup, NumberInput } from '@chakra-ui/react';
import { useEffect, useState } from 'react';
import { formatDuration } from '@/calendar/calendar.models';
import {
  CADENCE_MAX,
  CADENCE_MIN,
  MAX_REPEAT,
  PowerUnit,
  displayPower,
  parseDuration,
  powerFromInput,
} from './workoutEditor.models';

interface FieldProps<T> {
  label: string;
  value: T;
  onChange: (value: T) => void;
}

/**
 * A duration typed as "m:ss", "h:mm:ss" or minutes. It changes the block when the text can be
 * read, and shows the duration as m:ss again on blur.
 */
export const DurationInput = ({ label, value, onChange }: FieldProps<number>) => {
  const [text, setText] = useState(formatDuration(value));
  const parsed = parseDuration(text);
  useEffect(() => {
    // A change from elsewhere (another type) shows; the text being typed stays.
    setText((current) => (parseDuration(current) === value ? current : formatDuration(value)));
  }, [value]);

  return (
    <Field.Root invalid={parsed === null} width="24">
      <Field.Label textStyle="xs">{label}</Field.Label>
      <Input
        size="sm"
        value={text}
        inputMode="numeric"
        placeholder="m:ss"
        onChange={(e) => {
          setText(e.target.value);
          const ms = parseDuration(e.target.value);
          if (ms !== null) {
            onChange(ms);
          }
        }}
        onBlur={() => parsed !== null && setText(formatDuration(parsed))}
      />
    </Field.Root>
  );
};

/**
 * A number field whose text is kept while typing ("12." stays), so the value is only what can
 * be read. Empty is null, for `optional` fields.
 */
const NumberField = ({
  label,
  value,
  onChange,
  unit,
  min,
  max,
  step = 1,
  optional = false,
  placeholder,
  width = '28',
  hideLabel = false,
}: FieldProps<number | null> & {
  unit?: string;
  min?: number;
  max?: number;
  step?: number;
  optional?: boolean;
  placeholder?: string;
  width?: string;
  /** For a field whose meaning its row already shows; screen readers still get the label */
  hideLabel?: boolean;
}) => {
  const [text, setText] = useState(value === null ? '' : String(value));
  useEffect(() => {
    setText((current) => {
      const shown = current.trim() === '' ? null : Number(current);
      return shown === value ? current : value === null ? '' : String(value);
    });
  }, [value]);

  return (
    <Field.Root width={width}>
      <Field.Label textStyle="xs" srOnly={hideLabel}>
        {label}
      </Field.Label>
      <NumberInput.Root
        size="sm"
        width="full"
        value={text}
        min={min}
        max={max}
        step={step}
        allowMouseWheel={false}
        clampValueOnBlur={false}
        onValueChange={(e) => {
          setText(e.value);
          if (e.value.trim() === '') {
            if (optional) {
              onChange(null);
            }
          } else if (Number.isFinite(e.valueAsNumber)) {
            onChange(e.valueAsNumber);
          }
        }}>
        <InputGroup endElement={unit} endElementProps={{ pointerEvents: 'none', textStyle: 'xs' }}>
          <NumberInput.Input placeholder={placeholder} />
        </InputGroup>
      </NumberInput.Root>
    </Field.Root>
  );
};

/** A power (fraction of FTP), typed in watts at `ftp` or in % of FTP */
export const PowerInput = ({
  label,
  value,
  onChange,
  unit,
  ftp,
}: FieldProps<number> & { unit: PowerUnit; ftp: number }) => (
  <NumberField
    label={label}
    value={displayPower(value, unit, ftp)}
    onChange={(typed) => typed !== null && onChange(powerFromInput(typed, unit, ftp))}
    unit={unit === 'watts' ? 'W' : '%'}
    min={0}
    step={unit === 'watts' ? 5 : 1}
  />
);

/** A cadence target in rpm, empty for none */
export const CadenceInput = ({ label, value, onChange }: FieldProps<number | null>) => (
  <NumberField
    label={label}
    value={value}
    onChange={(rpm) => onChange(rpm === null ? null : Math.round(rpm))}
    unit="rpm"
    min={CADENCE_MIN}
    max={CADENCE_MAX}
    step={5}
    optional
    placeholder="Any"
  />
);

/** How many times, 1 to 255, beside a heading that says what repeats */
export const RepeatInput = ({ label, value, onChange }: FieldProps<number>) => (
  <NumberField
    label={label}
    hideLabel
    value={value}
    onChange={(times) => times !== null && onChange(Math.round(times))}
    unit="×"
    min={1}
    max={MAX_REPEAT}
    width="20"
  />
);
