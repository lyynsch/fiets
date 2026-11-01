import { Badge, List, Stack, Text } from '@chakra-ui/react';
import { WorkoutBlock } from './workoutBlocks.models';
import { describeBlock } from './workoutProfile.models';

/** A workout's blocks in order, each as its kind and a few words; a repeat group with its own. */
export const BlockList = ({ blocks }: { blocks: WorkoutBlock[] }) => (
  <List.Root as="ol" variant="plain" gap={2}>
    {blocks.map((block, i) => (
      <BlockItem key={i} block={block} />
    ))}
  </List.Root>
);

const BlockItem = ({ block }: { block: WorkoutBlock }) => {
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
    return <List.Item>{line}</List.Item>;
  }
  return (
    <List.Item display="block">
      {line}
      <Stack borderStartWidth="2px" marginStart={4} marginTop={2} paddingStart={4}>
        <BlockList blocks={block.blocks} />
      </Stack>
    </List.Item>
  );
};
