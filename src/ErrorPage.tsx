import { Button, Code, Container, Stack, Text } from '@chakra-ui/react';
import { useEffect } from 'react';
import { FallbackProps } from 'react-error-boundary';
import { useRouteError } from 'react-router-dom';
import { Page } from '@/layout';

/** The message of what was thrown, which needn't be an `Error`. */
const messageOf = (error: unknown): string =>
  error instanceof Error ? error.message : String(error);

/**
 * What the rider sees after an error nothing else caught, with what it said, so it can be
 * reported. Uses nothing of the router: the top-level boundary shows it outside the router, and
 * a router hook there would throw again and leave a white page.
 */
export const ErrorPage = ({ error }: { error: unknown }) => {
  useEffect(() => {
    console.error('Unexpected error', error);
  }, [error]);

  return (
    <Page title="Oops!">
      <Stack gap={4} alignItems="flex-start">
        <Text>Sorry, an unexpected error has occurred.</Text>
        <Code variant="surface" whiteSpace="pre-wrap" wordBreak="break-word">
          {messageOf(error)}
        </Code>
        <Button onClick={() => (window.location.href = '/')}>Click here to reload the app</Button>
      </Stack>
    </Page>
  );
};

/** `ErrorPage` for the router's `errorElement`, with the error the route threw. */
export const RouteErrorPage = () => <ErrorPage error={useRouteError()} />;

/**
 * `ErrorPage` for the top-level `ErrorBoundary`, outside the router and so without the
 * `AppShell`: its margins here.
 */
export const BoundaryErrorPage = ({ error }: FallbackProps) => (
  <Container paddingY={{ base: 4, md: 6, lg: 8 }}>
    <ErrorPage error={error} />
  </Container>
);
