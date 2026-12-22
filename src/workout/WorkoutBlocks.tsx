import { Badge, List, Stack, Text } from '@chakra-ui/react';
import { CueLines } from './CueLines';
import { WorkoutBlock } from './workoutBlocks.models';
import { Cue } from './workoutLibrary.models';
import { describeBlock } from './workoutProfile.models';

/**
 * A workout's blocks in order, each as its kind and a few words, with its cues under it; a
 * repeat group with its own.
 */
export const BlockList = ({ blocks, cues = [] }: { blocks: WorkoutBlock[]; cues?: Cue[] }) => (
  <List.Root as="ol" variant="plain" gap={2}>
    {blocks.map((block, i) => (
      <BlockItem
        key={i}
        block={block}
        cues={cues.filter((cue) => cue.block === i).map((cue, j) => ({ ...cue, key: j }))}
      />
    ))}
  </List.Root>
);

const BlockItem = ({
  block,
  cues,
}: {
  block: WorkoutBlock;
  cues: { key: number; offsetMs: number; message: string }[];
}) => {
  const { kind, detail } = describeBlock(block);
  const line = (
    <Stack direction="row" alignItems="baseline" gap={3}>
      <Badge
        variant={block.type === 'repeat' ? 'solid' : 'surface'}
        minWidth="20"
        justifyContent="center">
        {kind}
      </Badge>
      <Text textStyle="sm">{detail}</Text>
    </Stack>
  );
  if (block.type !== 'repeat') {
    return (
      <List.Item display="block">
        {line}
        <Stack marginStart={4} marginTop={1}>
          <CueLines cues={cues} />
        </Stack>
      </List.Item>
    );
  }
  return (
    <List.Item display="block">
      {line}
      <Stack marginStart={4} marginTop={1}>
        <CueLines cues={cues} />
      </Stack>
      <Stack borderStartWidth="2px" marginStart={4} marginTop={2} paddingStart={4}>
        <BlockList blocks={block.blocks} />
      </Stack>
    </List.Item>
  );
};
