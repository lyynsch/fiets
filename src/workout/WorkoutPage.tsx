import { Container, Flex, Heading, Text } from '@chakra-ui/react';

export const WorkoutPage = () => {
  return (
    <Flex direction="column">
      <Heading>Workouts</Heading>
      <Container>
        <Text>This is where you can view your workouts soon(tm)</Text>
      </Container>
    </Flex>
  );
};
