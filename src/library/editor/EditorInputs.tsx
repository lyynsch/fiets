import { Field, Input, InputGroup, NativeSelect, NumberInput, TagsInput } from '@chakra-ui/react';
import { useEffect, useState } from 'react';
import { formatDuration } from '@/calendar/calendar.models';
import { WORKOUT_CATEGORIES, WorkoutCategory } from '@/workout/workoutLibrary.models';
import {
  CADENCE_MAX,
  CADENCE_MIN,
  MAX_REPEAT,
  MAX_RESISTANCE,
  MAX_TAGS,
  MAX_TAG_LENGTH,
  canAddTag,
  displayPower,
  parseDuration,
  powerFromPercent,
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

/** A power (fraction of FTP), typed in whole % of FTP */
export const PowerInput = ({ label, value, onChange }: FieldProps<number>) => (
  <NumberField
    label={label}
    value={displayPower(value)}
    onChange={(percent) => percent !== null && onChange(powerFromPercent(percent))}
    unit="%"
    min={0}
  />
);

/** A resistance in whole % of the trainer's range */
export const ResistanceInput = ({ label, value, onChange }: FieldProps<number>) => (
  <NumberField
    label={label}
    value={value}
    onChange={(percent) => percent !== null && onChange(Math.round(percent))}
    unit="%"
    min={0}
    max={MAX_RESISTANCE}
    step={5}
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

/** The workout's kind of training, or none */
export const CategorySelect = ({
  value,
  onChange,
}: {
  value: WorkoutCategory | null;
  onChange: (value: WorkoutCategory | null) => void;
}) => (
  <Field.Root>
    <Field.Label>Category</Field.Label>
    <NativeSelect.Root>
      <NativeSelect.Field
        value={value ?? ''}
        onChange={(e) => {
          const picked = WORKOUT_CATEGORIES.find((c) => c.value === e.currentTarget.value);
          onChange(picked?.value ?? null);
        }}>
        <option value="">None</option>
        {WORKOUT_CATEGORIES.map((category) => (
          <option key={category.value} value={category.value}>
            {category.label}
          </option>
        ))}
      </NativeSelect.Field>
      <NativeSelect.Indicator />
    </NativeSelect.Root>
  </Field.Root>
);

/**
 * The rider's own tags: each added with Enter or a comma, or by leaving the field, so one still
 * being typed isn't lost on save.
 */
export const TagsField = ({
  value,
  onChange,
}: {
  value: string[];
  onChange: (value: string[]) => void;
}) => (
  <TagsInput.Root
    value={value}
    onValueChange={(e) => onChange(e.value)}
    max={MAX_TAGS}
    validate={(e) => canAddTag(e.value, e.inputValue)}
    blurBehavior="add"
    addOnPaste>
    <TagsInput.Label>Tags</TagsInput.Label>
    <TagsInput.Control>
      <TagsInput.Items />
      <TagsInput.Input placeholder="Add a tag, optional" maxLength={MAX_TAG_LENGTH} />
    </TagsInput.Control>
  </TagsInput.Root>
);
