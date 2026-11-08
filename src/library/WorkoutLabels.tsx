import { Badge, HStack, StackProps, Tag, Text } from '@chakra-ui/react';
import { WORKOUT_CATEGORIES, WorkoutCategory } from '@/workout/workoutLibrary.models';

interface WorkoutLabelsProps extends Omit<StackProps, 'children'> {
  category: WorkoutCategory | null;
  tags: string[];
  /** How many tags to show, the others counted; left out: all */
  limit?: number;
  /** Below this width only the category is shown */
  hideTagsBelow?: 'sm' | 'md';
}

/** A workout's category and tags; nothing when it has neither. */
export const WorkoutLabels = ({
  category,
  tags,
  limit,
  hideTagsBelow,
  ...stackProps
}: WorkoutLabelsProps) => {
  if (category === null && tags.length === 0) {
    return null;
  }
  const label = WORKOUT_CATEGORIES.find((c) => c.value === category)?.label;
  const shown = limit === undefined ? tags : tags.slice(0, limit);
  const hidden = tags.length - shown.length;
  return (
    <HStack gap={1.5} wrap="wrap" {...stackProps}>
      {label && <Badge colorPalette="blue">{label}</Badge>}
      {shown.map((tag) => (
        <Tag.Root key={tag} size="sm" variant="outline" hideBelow={hideTagsBelow}>
          <Tag.Label>{tag}</Tag.Label>
        </Tag.Root>
      ))}
      {hidden > 0 && (
        <Text as="span" textStyle="xs" color="fg.muted" hideBelow={hideTagsBelow}>
          +{hidden}
        </Text>
      )}
    </HStack>
  );
};
