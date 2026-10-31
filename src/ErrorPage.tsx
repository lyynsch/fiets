import { Button, Stack, Text } from '@chakra-ui/react';
import { useCallback } from 'react';
import { useRouteError } from 'react-router-dom';
import { Page } from '@/layout';

export const ErrorPage = () => {
  const error = useRouteError() as Error;
  console.error(JSON.stringify(error));

  const refreshPage = useCallback(() => (window.location.href = '/'), []);

  return (
    <Page title="Oops!">
      <Stack gap={4} alignItems="flex-start">
        <Text>Sorry, an unexpected error has occurred.</Text>
        <Button onClick={refreshPage}>Click here to reload the app</Button>
      </Stack>
    </Page>
  );
};
