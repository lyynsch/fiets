import { Box, Flex, Progress, Text } from '@chakra-ui/react';
import { ReactNode } from 'react';

interface RideTileProps {
  label: string;
  /** At the label's end, e.g. how far off the target */
  aside?: ReactNode;
  /**
   * A palette to tint the tile with, and a band along its start: the power tile's color for
   * how close the power is to the target. None: a plain tile.
   */
  colorPalette?: string;
  children: ReactNode;
}

/** One of the ride screen's tiles: a small label above values big enough to read from the bike */
export const RideTile = ({ label, aside, colorPalette, children }: RideTileProps) => (
  <Flex
    direction="column"
    gap={2}
    padding={{ base: 4, lg: 5 }}
    borderWidth="1px"
    borderRadius="l3"
    bg={colorPalette ? 'colorPalette.subtle' : 'bg.panel'}
    colorPalette={colorPalette}
    borderStartWidth={colorPalette ? '8px' : '1px'}
    borderStartColor={colorPalette ? 'colorPalette.solid' : undefined}
    transition="background 0.3s, border-color 0.3s"
    minWidth={0}>
    <Flex justifyContent="space-between" alignItems="center" gap={2}>
      <Text
        textStyle="sm"
        fontWeight="semibold"
        letterSpacing="wider"
        textTransform="uppercase"
        color="fg.muted">
        {label}
      </Text>
      {aside}
    </Flex>
    {children}
  </Flex>
);

/** A value to read from the bike, with its unit smaller beside it */
export const BigValue = ({ value, unit }: { value: string | number; unit?: string }) => (
  <Text
    fontSize={{ base: '5xl', lg: '7xl' }}
    fontWeight="semibold"
    lineHeight="1"
    fontVariantNumeric="tabular-nums"
    whiteSpace="nowrap">
    {value}
    {unit && (
      <Box as="span" fontSize={{ base: '2xl', lg: '3xl' }} color="fg.muted" marginStart={2}>
        {unit}
      </Box>
    )}
  </Text>
);

/** A smaller line under a big value */
export const SubValue = ({ children }: { children: ReactNode }) => (
  <Text textStyle={{ base: 'md', lg: 'lg' }} color="fg.muted" fontVariantNumeric="tabular-nums">
    {children}
  </Text>
);

/** How far along: 0..1 */
export const TileProgress = ({ fraction }: { fraction: number }) => (
  <Progress.Root value={Math.min(100, Math.max(0, fraction * 100))} size="sm" marginTop="auto">
    <Progress.Track>
      <Progress.Range />
    </Progress.Track>
  </Progress.Root>
);
