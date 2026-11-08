import { Button, Flex, Heading, HStack } from '@chakra-ui/react';
import { LuPlay, LuSquare } from 'react-icons/lu';

interface PauseOverlayProps {
  onResume: () => void;
  onStop: () => void;
}

/** Laid over the tiles while the workout is paused: the two ways on, big enough for the bike */
export const PauseOverlay = ({ onResume, onStop }: PauseOverlayProps) => (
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
    <Heading as="h2" size={{ base: '2xl', lg: '4xl' }}>
      Paused
    </Heading>
    <HStack gap={4}>
      <Button size="2xl" minWidth={{ base: 32, sm: 44 }} onClick={onResume}>
        <LuPlay /> Resume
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
