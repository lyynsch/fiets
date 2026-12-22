import { Button, Flex, Heading, HStack, Text } from '@chakra-ui/react';
import { LuPlay, LuSquare } from 'react-icons/lu';

interface PauseOverlayProps {
  /** Paused until the rider pedals (the backend's auto pause), not by them */
  waitsForPedalling: boolean;
  /** Whether the workout has started: not while it waits for the rider's first pedalling */
  started: boolean;
  onResume: () => void;
  onStop: () => void;
}

/**
 * Laid over the tiles while the workout is paused: the two ways on, big enough for the bike.
 * A pause until the rider pedals says that pedalling goes on.
 */
export const PauseOverlay = ({
  waitsForPedalling,
  started,
  onResume,
  onStop,
}: PauseOverlayProps) => (
  <Flex
    position="absolute"
    inset={0}
    direction="column"
    alignItems="center"
    justifyContent="center"
    gap={{ base: 4, lg: 6 }}
    padding={4}
    borderRadius="l3"
    bg="bg/70"
    backdropFilter="blur(6px)">
    <Heading as="h2" size={{ base: '2xl', lg: '4xl' }} textAlign="center">
      {waitsForPedalling ? (started ? 'Paused' : 'Ready') : 'Paused'}
    </Heading>
    {waitsForPedalling && (
      <Text textStyle={{ base: 'lg', lg: 'xl' }} color="fg.muted" textAlign="center">
        {started ? 'Pedal to go on' : 'Start pedalling to begin the workout'}
      </Text>
    )}
    <HStack gap={4}>
      <Button size="2xl" minWidth={{ base: 32, sm: 44 }} onClick={onResume}>
        <LuPlay /> {started ? 'Resume' : 'Start'}
      </Button>
      <Button
        size="2xl"
        minWidth={{ base: 32, sm: 44 }}
        variant="outline"
        colorPalette="red"
        onClick={onStop}>
        <LuSquare /> Stop
      </Button>
    </HStack>
  </Flex>
);
