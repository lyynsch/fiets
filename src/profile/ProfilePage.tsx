import { Button, Field, Flex, Input, NumberInput, Text } from '@chakra-ui/react';
import { useState } from 'react';
import { errorMessage, showError } from '@/errors';
import { toaster } from '@/components/ui/toaster';
import { Page } from '@/layout';
import { UserProfile } from './profile.models';
import { useSaveUserProfile, useUserProfile } from './useUserProfile';

const EMPTY_PROFILE: UserProfile = { name: '', weightKg: null, ftp: null };

export const ProfilePage = () => {
  const profile = useUserProfile();

  return (
    <Page title="Profile">
      <Flex direction="column" maxWidth="sm">
        {profile.isPending && <Text>Loading…</Text>}
        {profile.isError && (
          <Text color="fg.error">
            The profile could not be loaded. {errorMessage(profile.error)}
          </Text>
        )}
        {profile.isSuccess && <ProfileForm saved={profile.data ?? EMPTY_PROFILE} />}
      </Flex>
    </Page>
  );
};

/** An empty number field is a value left out (null). */
const asOptionalNumber = (value: number): number | null => (Number.isNaN(value) ? null : value);

const ProfileForm = ({ saved }: { saved: UserProfile }) => {
  const [draft, setDraft] = useState(saved);
  const save = useSaveUserProfile();

  const submit = () =>
    save.mutate(draft, {
      onSuccess: (profile) => {
        setDraft(profile);
        toaster.create({ type: 'success', title: 'Profile saved' });
      },
      onError: (e) => showError('Failed to save the profile', e),
    });

  return (
    <Flex direction="column" rowGap={4}>
      <Field.Root>
        <Field.Label>Name</Field.Label>
        <Input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
      </Field.Root>
      <Field.Root>
        <Field.Label>Weight (kg)</Field.Label>
        <NumberInput.Root
          value={draft.weightKg === null ? '' : `${draft.weightKg}`}
          min={1}
          max={300}
          step={0.1}
          onValueChange={(e) =>
            setDraft({ ...draft, weightKg: asOptionalNumber(e.valueAsNumber) })
          }>
          <NumberInput.Control />
          <NumberInput.Input />
        </NumberInput.Root>
      </Field.Root>
      <Field.Root>
        <Field.Label>FTP (W)</Field.Label>
        <NumberInput.Root
          value={draft.ftp === null ? '' : `${draft.ftp}`}
          min={10}
          max={800}
          onValueChange={(e) => {
            const ftp = asOptionalNumber(e.valueAsNumber);
            setDraft({ ...draft, ftp: ftp === null ? null : Math.round(ftp) });
          }}>
          <NumberInput.Control />
          <NumberInput.Input />
        </NumberInput.Root>
        <Field.HelperText>The workout page starts with this FTP</Field.HelperText>
      </Field.Root>
      <Button onClick={submit} loading={save.isPending} alignSelf="start">
        Save
      </Button>
    </Flex>
  );
};
