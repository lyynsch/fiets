import { HStack, Icon, List, Text } from '@chakra-ui/react';
import { LuMessageSquareText } from 'react-icons/lu';
import { formatDuration } from '@/calendar/calendar.models';

export interface CueLine {
  key: string | number;
  /** From the start of its block */
  offsetMs: number;
  message: string;
}

interface CueLinesProps {
  cues: CueLine[];
  /** The block's duration: a cue at or after it is marked as one that goes when saved */
  blockDurationMs?: number;
}

/** A block's cues, each with its time in the block, under the block */
export const CueLines = ({ cues, blockDurationMs }: CueLinesProps) =>
  cues.length === 0 ? null : (
    <List.Root variant="plain" gap={1} aria-label="Messages">
      {cues.map((cue) => {
        const past = blockDurationMs !== undefined && cue.offsetMs >= blockDurationMs;
        return (
          <List.Item key={cue.key}>
            <HStack gap={2} alignItems="baseline" color={past ? 'fg.subtle' : 'fg.muted'}>
              <Icon size="sm" alignSelf="center" flexShrink={0}>
                <LuMessageSquareText />
              </Icon>
              <Text textStyle="sm" fontVariantNumeric="tabular-nums" flexShrink={0}>
                {formatDuration(cue.offsetMs)}
              </Text>
              <Text textStyle="sm" textDecoration={past ? 'line-through' : undefined}>
                {cue.message}
              </Text>
              {past && (
                <Text textStyle="xs" flexShrink={0}>
                  (after the block ends: goes when saved)
                </Text>
              )}
            </HStack>
          </List.Item>
        );
      })}
    </List.Root>
  );
