import { Button, HStack, RadioGroup, Stack, Text } from '@chakra-ui/react';
import { useState } from 'react';
import { LuDownload } from 'react-icons/lu';
import { EXPORT_FORMATS, ExportFormat } from './export.models';
import { useExportData } from './useExportData';

/** Everything the rider has in Fiets as a zip, its tables in the format they pick. */
export const DataExport = () => {
  const [format, setFormat] = useState<ExportFormat>('csv');
  const exportData = useExportData();

  return (
    <Stack gap={4} paddingX={4} paddingY={3}>
      <Text color="fg.muted">
        Your profile, workouts, plans and rides in one zip file. The workouts are in it as .zwo and
        the rides as FIT files, which other training apps read, and all of it in the format you pick
        here.
      </Text>
      <RadioGroup.Root
        aria-label="Format"
        value={format}
        onValueChange={({ value }) => setFormat(value as ExportFormat)}
        disabled={exportData.isPending}>
        <Stack gap={3}>
          {EXPORT_FORMATS.map(({ value, label, description }) => (
            <RadioGroup.Item key={value} value={value} alignItems="flex-start">
              <RadioGroup.ItemHiddenInput />
              <RadioGroup.ItemIndicator />
              <RadioGroup.ItemText>
                {label}
                <Text color="fg.muted" fontWeight="normal">
                  {description}
                </Text>
              </RadioGroup.ItemText>
            </RadioGroup.Item>
          ))}
        </Stack>
      </RadioGroup.Root>
      <Text color="fg.muted">
        A ride recorded on another device is exported without its recording: export there to get it.
      </Text>
      <HStack>
        <Button
          size="sm"
          loading={exportData.isPending}
          loadingText="Exporting…"
          onClick={() => exportData.mutate(format)}>
          <LuDownload /> Export…
        </Button>
      </HStack>
    </Stack>
  );
};
