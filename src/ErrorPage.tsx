import { Button, Flex, Heading, Text } from '@chakra-ui/react';
import { useCallback } from 'react';
import { useRouteError } from 'react-router-dom';

export const ErrorPage = () => {
  const error = useRouteError() as Error;
  console.error(JSON.stringify(error));

  const refreshPage = useCallback(() => (window.location.href = '/'), []);

  return (
    <Flex direction="column">
      <Heading>Oops!</Heading>
      <Text>Sorry, an unexpected error has occurred.</Text>
      <Button onClick={refreshPage}>Click here to reload the app</Button>
    </Flex>
  );
};
