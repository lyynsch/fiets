import { Flex, Icon, Text } from '@chakra-ui/react';
import { LuMessageSquareText } from 'react-icons/lu';

/**
 * The workout's message for the rider now, big enough to read from the bike. It keeps its
 * place while there is none, so the tiles under it don't jump when one comes or goes, and a
 * screen reader reads each one out.
 */
export const CueBanner = ({ message }: { message: string | null }) => (
  <Flex
    role="status"
    aria-live="polite"
    aria-label="Message"
    alignItems="center"
    gap={3}
    minHeight="12"
    paddingX={4}
    paddingY={1}
    borderRadius="l3"
    colorPalette="blue"
    bg={message ? 'colorPalette.subtle' : 'transparent'}
    borderStartWidth={message ? '8px' : '0'}
    borderStartColor="colorPalette.solid"
    transition="background 0.3s">
    {message && (
      <>
        <Icon size="lg" color="colorPalette.fg" flexShrink={0}>
          <LuMessageSquareText />
        </Icon>
        <Text
          fontSize={{ base: 'xl', lg: '2xl' }}
          fontWeight="semibold"
          lineHeight="short"
          whiteSpace="pre-line">
          {message}
        </Text>
      </>
    )}
  </Flex>
);
