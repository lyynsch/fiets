import { Box, Button, Flex, Grid, IconButton, Text } from '@chakra-ui/react';
import { LuMinus, LuPlus } from 'react-icons/lu';
import { MAX_PERCENT, MIN_PERCENT } from './ride.models';

interface IntensityBarProps {
  percent: number;
  onStep: (steps: number) => void;
  onReset: () => void;
}

/**
 * Makes the workout harder or easier by 1 % of every target per tap: a low bar that stays at
 * the bottom of the window, its buttons solid and wide, to hit from the bike. ↑ and ↓ do the
 * same.
 */
export const IntensityBar = ({ percent, onStep, onReset }: IntensityBarProps) => (
  <Grid
    position="sticky"
    bottom={0}
    zIndex={1}
    templateColumns={{ base: '1fr auto', sm: '1fr auto 1fr' }}
    alignItems="center"
    gap={3}
    paddingX={{ base: 3, lg: 5 }}
    paddingY={2}
    borderWidth="1px"
    borderRadius="l3"
    bg="bg.panel">
    <Text
      display={{ base: 'none', sm: 'block' }}
      textStyle="sm"
      fontWeight="semibold"
      letterSpacing="wider"
      textTransform="uppercase"
      color="fg.muted">
      Intensity
    </Text>
    <Flex alignItems="center" gap={{ base: 2, sm: 4 }}>
      <IconButton
        aria-label="Easier by 1 %"
        size="xl"
        minWidth={{ base: 14, sm: 24 }}
        onClick={() => onStep(-1)}
        disabled={percent <= MIN_PERCENT}>
        <LuMinus />
      </IconButton>
      <Text
        fontSize={{ base: '3xl', lg: '4xl' }}
        fontWeight="semibold"
        lineHeight="1"
        minWidth="24"
        textAlign="center"
        fontVariantNumeric="tabular-nums"
        whiteSpace="nowrap">
        {percent}
        <Box as="span" fontSize="xl" color="fg.muted" marginStart={1}>
          %
        </Box>
      </Text>
      <IconButton
        aria-label="Harder by 1 %"
        size="xl"
        minWidth={{ base: 14, sm: 24 }}
        onClick={() => onStep(1)}
        disabled={percent >= MAX_PERCENT}>
        <LuPlus />
      </IconButton>
    </Flex>
    <Button
      size="sm"
      variant="ghost"
      justifySelf="end"
      onClick={onReset}
      aria-label="Reset to 100 %"
      visibility={percent === 100 ? 'hidden' : undefined}>
      Reset
    </Button>
  </Grid>
);
