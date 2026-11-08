import {
  Button,
  Flex,
  HStack,
  Input,
  InputGroup,
  Menu,
  NativeSelect,
  Portal,
  Stack,
  Switch,
  Text,
} from '@chakra-ui/react';
import { LuChevronDown, LuSearch, LuTags } from 'react-icons/lu';
import {
  CATEGORY_FILTERS,
  DURATION_FILTERS,
  LibraryFilters,
  NO_FILTERS,
  isFiltering,
  toggleTag,
} from './library.models';

interface LibraryFilterBarProps {
  filters: LibraryFilters;
  onChange: (filters: LibraryFilters) => void;
  /** Every tag in use, to choose from */
  tags: string[];
  shown: number;
  total: number;
  grouped: boolean;
  onGroupedChange: (grouped: boolean) => void;
}

/** Search by name, the category, duration and tag filters, and grouping by category. */
export const LibraryFilterBar = ({
  filters,
  onChange,
  tags,
  shown,
  total,
  grouped,
  onGroupedChange,
}: LibraryFilterBarProps) => (
  <Stack gap={2}>
    <Flex gap={3} wrap="wrap" alignItems="center">
      <InputGroup flex="1 1 16rem" startElement={<LuSearch />}>
        <Input
          value={filters.search}
          onChange={(e) => onChange({ ...filters, search: e.target.value })}
          placeholder="Search by name"
          aria-label="Search by name"
        />
      </InputGroup>
      <FilterSelect
        label="Category"
        value={filters.category}
        options={CATEGORY_FILTERS}
        onChange={(category) => onChange({ ...filters, category })}
      />
      <FilterSelect
        label="Duration"
        value={filters.duration}
        options={DURATION_FILTERS}
        onChange={(duration) => onChange({ ...filters, duration })}
      />
      <TagsMenu
        tags={tags}
        selected={filters.tags}
        onToggle={(tag) => onChange({ ...filters, tags: toggleTag(filters.tags, tag) })}
      />
      <Switch.Root checked={grouped} onCheckedChange={(e) => onGroupedChange(e.checked)}>
        <Switch.HiddenInput />
        <Switch.Control />
        <Switch.Label>Group by category</Switch.Label>
      </Switch.Root>
    </Flex>
    {isFiltering(filters) && (
      <HStack gap={2}>
        <Text textStyle="sm" color="fg.muted" aria-live="polite">
          {shown} of {total} workouts
        </Text>
        <Button variant="plain" size="xs" onClick={() => onChange(NO_FILTERS)}>
          Clear filters
        </Button>
      </HStack>
    )}
  </Stack>
);

const FilterSelect = <T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) => (
  <NativeSelect.Root width="44">
    <NativeSelect.Field
      aria-label={label}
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

/** The tags to filter by, staying open while several are ticked. */
const TagsMenu = ({
  tags,
  selected,
  onToggle,
}: {
  tags: string[];
  selected: string[];
  onToggle: (tag: string) => void;
}) => (
  <Menu.Root closeOnSelect={false}>
    <Menu.Trigger asChild>
      <Button variant="outline" disabled={tags.length === 0}>
        <LuTags /> Tags{selected.length > 0 && ` (${selected.length})`} <LuChevronDown />
      </Button>
    </Menu.Trigger>
    <Portal>
      <Menu.Positioner>
        <Menu.Content maxHeight="72" overflowY="auto">
          {tags.map((tag) => (
            <Menu.CheckboxItem
              key={tag}
              value={tag}
              checked={selected.some((s) => s.toLowerCase() === tag.toLowerCase())}
              onCheckedChange={() => onToggle(tag)}>
              {tag}
              <Menu.ItemIndicator />
            </Menu.CheckboxItem>
          ))}
        </Menu.Content>
      </Menu.Positioner>
    </Portal>
  </Menu.Root>
);
