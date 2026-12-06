import {
  Button,
  Card,
  Field,
  Flex,
  Heading,
  HStack,
  Input,
  NativeSelect,
  NumberInput,
  Stack,
  StackSeparator,
  Text,
} from '@chakra-ui/react';
import { FormEvent, KeyboardEvent, ReactNode, useEffect, useRef, useState } from 'react';
import { LuPencil } from 'react-icons/lu';
import { errorMessage, showError } from '@/errors';
import { IntervalsConnection } from '@/intervals/IntervalsConnection';
import { SyncConnection } from '@/sync/SyncConnection';
import { Page } from '@/layout';
import {
  DATE_FORMATS,
  DateFormat,
  EMPTY_PROFILE,
  FTP_LIMITS,
  UserProfile,
  WEIGHT_UNIT_LABELS,
  WeightUnit,
  dateFormatLabel,
  formatWeight,
  ftpError,
  parseOptionalNumber,
  weightError,
  weightInUnit,
  weightLimits,
  weightToKg,
} from './profile.models';
import { useSaveUserProfile, useUserProfile } from './useUserProfile';

export const ProfilePage = () => {
  const profile = useUserProfile();

  return (
    <Page title="Profile">
      <Flex direction="column" maxWidth="md">
        {profile.isPending && <Text>Loading…</Text>}
        {profile.isError && (
          <Text color="fg.error">
            The profile could not be loaded. {errorMessage(profile.error)}
          </Text>
        )}
        {profile.isSuccess && <ProfileFields saved={profile.data ?? EMPTY_PROFILE} />}
      </Flex>
    </Page>
  );
};

type FieldName = keyof UserProfile;

/** One field is edited at a time, and each save changes only that field of the saved profile. */
const ProfileFields = ({ saved }: { saved: UserProfile }) => {
  const [editing, setEditing] = useState<FieldName | null>(null);
  const save = useSaveUserProfile();
  const today = new Date();

  const update = (change: Partial<UserProfile>) =>
    save.mutate(
      { ...saved, ...change },
      {
        onSuccess: () => setEditing(null),
        onError: (e) => showError('Failed to save the profile', e),
      }
    );

  const rowProps = (field: FieldName) => ({
    isEditing: editing === field,
    isLocked: editing !== null && editing !== field,
    isSaving: save.isPending,
    onEdit: () => setEditing(field),
    onCancel: () => setEditing(null),
  });

  const { weightKg, weightUnit, ftp } = saved;
  const unitLabel = WEIGHT_UNIT_LABELS[weightUnit];

  return (
    <Stack gap={6}>
      <Section title="About you">
        <ProfileRow
          {...rowProps('name')}
          label="Name"
          display={saved.name || null}
          initial={saved.name}
          onSave={(name) => update({ name })}>
          {(draft, setDraft) => (
            <Input autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} />
          )}
        </ProfileRow>
        <ProfileRow<string>
          {...rowProps('weightKg')}
          label="Weight"
          display={weightKg === null ? null : formatWeight(weightKg, weightUnit)}
          initial={weightKg === null ? '' : `${weightInUnit(weightKg, weightUnit)}`}
          validate={(draft) => weightError(draft, weightUnit)}
          onSave={(draft) => {
            const value = parseOptionalNumber(draft);
            update({ weightKg: value === null ? null : weightToKg(value, weightUnit) });
          }}>
          {(draft, setDraft) => (
            <NumberEditor
              value={draft}
              onChange={setDraft}
              {...weightLimits(weightUnit)}
              step={0.1}
              unit={unitLabel}
            />
          )}
        </ProfileRow>
        <ProfileRow<string>
          {...rowProps('ftp')}
          label="FTP"
          helperText="The workout page starts with this FTP"
          display={ftp === null ? null : `${ftp} W`}
          initial={ftp === null ? '' : `${ftp}`}
          validate={ftpError}
          onSave={(draft) => {
            const value = parseOptionalNumber(draft);
            update({ ftp: value === null ? null : Math.round(value) });
          }}>
          {(draft, setDraft) => (
            <NumberEditor value={draft} onChange={setDraft} {...FTP_LIMITS} step={1} unit="W" />
          )}
        </ProfileRow>
      </Section>
      <Section title="Preferences">
        <ProfileRow<DateFormat>
          {...rowProps('dateFormat')}
          label="Date format"
          display={dateFormatLabel(saved.dateFormat, today)}
          initial={saved.dateFormat}
          onSave={(dateFormat) => update({ dateFormat })}>
          {(draft, setDraft) => (
            <SelectEditor
              value={draft}
              onChange={setDraft}
              options={DATE_FORMATS.map((format) => ({
                value: format,
                label: dateFormatLabel(format, today),
              }))}
            />
          )}
        </ProfileRow>
        <ProfileRow<WeightUnit>
          {...rowProps('weightUnit')}
          label="Weight unit"
          display={unitLabel}
          initial={weightUnit}
          onSave={(unit) => update({ weightUnit: unit })}>
          {(draft, setDraft) => (
            <SelectEditor
              value={draft}
              onChange={setDraft}
              options={(['kg', 'lb'] as const).map((unit) => ({
                value: unit,
                label: WEIGHT_UNIT_LABELS[unit],
              }))}
            />
          )}
        </ProfileRow>
      </Section>
      <Section title="intervals.icu">
        <IntervalsConnection />
      </Section>
      <Section title="Sync between devices">
        <SyncConnection />
      </Section>
    </Stack>
  );
};

const Section = ({ title, children }: { title: string; children: ReactNode }) => (
  <Stack gap={2}>
    <Heading as="h2" size="sm">
      {title}
    </Heading>
    <Card.Root size="sm">
      <Stack separator={<StackSeparator />} gap={0}>
        {children}
      </Stack>
    </Card.Root>
  </Stack>
);

interface ProfileRowProps<T extends string> {
  label: string;
  helperText?: string;
  /** The saved value as read; null shows that it isn't set. */
  display: string | null;
  /** The saved value as the editor starts with it */
  initial: T;
  /** Why the draft can't be saved, or null */
  validate?: (draft: T) => string | null;
  onSave: (draft: T) => void;
  isEditing: boolean;
  /** Another field is being edited */
  isLocked: boolean;
  isSaving: boolean;
  onEdit: () => void;
  onCancel: () => void;
  children: (draft: T, setDraft: (draft: T) => void) => ReactNode;
}

const ProfileRow = <T extends string>({
  label,
  display,
  isEditing,
  isLocked,
  onEdit,
  ...editor
}: ProfileRowProps<T>) => {
  const editButton = useRef<HTMLButtonElement>(null);
  const wasEditing = useRef(false);

  // Back from the editor, the keyboard continues where it left off.
  useEffect(() => {
    if (wasEditing.current && !isEditing) {
      editButton.current?.focus();
    }
    wasEditing.current = isEditing;
  }, [isEditing]);

  if (isEditing) {
    return <RowEditor label={label} {...editor} />;
  }
  return (
    <Flex alignItems="center" justifyContent="space-between" gap={3} paddingX={4} paddingY={3}>
      <Stack gap={0.5} minWidth={0}>
        <Text textStyle="sm" color="fg.muted">
          {label}
        </Text>
        {display === null ? <Text color="fg.subtle">Not set</Text> : <Text>{display}</Text>}
      </Stack>
      <Button
        ref={editButton}
        aria-label={`Edit ${label.toLowerCase()}`}
        variant="ghost"
        size="sm"
        disabled={isLocked}
        onClick={onEdit}>
        <LuPencil />
        Edit
      </Button>
    </Flex>
  );
};

type RowEditorProps<T extends string> = Pick<
  ProfileRowProps<T>,
  'label' | 'helperText' | 'initial' | 'validate' | 'onSave' | 'isSaving' | 'onCancel' | 'children'
>;

const RowEditor = <T extends string>({
  label,
  helperText,
  initial,
  validate,
  onSave,
  isSaving,
  onCancel,
  children,
}: RowEditorProps<T>) => {
  const [draft, setDraft] = useState(initial);
  const error = validate?.(draft) ?? null;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (error !== null || isSaving) {
      return;
    }
    // Saving what wasn't changed could only lose precision, through the rounding for display.
    if (draft === initial) {
      onCancel();
    } else {
      onSave(draft);
    }
  };

  const cancelOnEscape = (e: KeyboardEvent) => {
    if (e.key === 'Escape' && !isSaving) {
      onCancel();
    }
  };

  return (
    <form onSubmit={submit} onKeyDown={cancelOnEscape}>
      <Stack gap={3} paddingX={4} paddingY={3}>
        <Field.Root invalid={error !== null}>
          <Field.Label fontWeight="normal" color="fg.muted">
            {label}
          </Field.Label>
          {children(draft, setDraft)}
          {helperText && <Field.HelperText>{helperText}</Field.HelperText>}
          {error && <Field.ErrorText>{error}</Field.ErrorText>}
        </Field.Root>
        <HStack gap={2}>
          <Button type="submit" size="sm" loading={isSaving} disabled={error !== null}>
            Save
          </Button>
          <Button variant="ghost" size="sm" disabled={isSaving} onClick={onCancel}>
            Cancel
          </Button>
        </HStack>
      </Stack>
    </form>
  );
};

interface NumberEditorProps {
  value: string;
  onChange: (value: string) => void;
  min: number;
  max: number;
  step: number;
  unit: string;
}

/** Out of range is said below the field, not corrected while the rider isn't looking. */
const NumberEditor = ({ value, onChange, min, max, step, unit }: NumberEditorProps) => {
  const input = useRef<HTMLInputElement>(null);

  // Not autoFocus: that comes before the number input is set up, and it then ignores typing.
  useEffect(() => {
    input.current?.focus();
  }, []);

  return (
    <HStack gap={2} width="full">
      <NumberInput.Root
        flex={1}
        value={value}
        min={min}
        max={max}
        step={step}
        clampValueOnBlur={false}
        formatOptions={{ useGrouping: false, maximumFractionDigits: 3 }}
        onValueChange={(e) => onChange(e.value)}>
        <NumberInput.Control />
        <NumberInput.Input ref={input} />
      </NumberInput.Root>
      <Text color="fg.muted">{unit}</Text>
    </HStack>
  );
};

interface SelectEditorProps<T extends string> {
  value: T;
  onChange: (value: T) => void;
  options: { value: T; label: string }[];
}

const SelectEditor = <T extends string>({ value, onChange, options }: SelectEditorProps<T>) => (
  <NativeSelect.Root>
    <NativeSelect.Field
      autoFocus
      value={value}
      onChange={(e) => {
        const picked = options.find((option) => option.value === e.currentTarget.value);
        if (picked) {
          onChange(picked.value);
        }
      }}>
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </NativeSelect.Field>
    <NativeSelect.Indicator />
  </NativeSelect.Root>
);
