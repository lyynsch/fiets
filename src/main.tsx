import React from 'react';
import ReactDOM from 'react-dom/client';
import './styles.css';
import { ChakraProvider } from '@chakra-ui/react';
import { ErrorBoundary } from 'react-error-boundary';

import { RouterProvider } from 'react-router-dom';
import { ErrorPage } from './ErrorPage';
import { router } from './routing';


import {
  QueryClient,
  QueryClientProvider,
} from '@tanstack/react-query';
import { ReactQueryDevtools } from '@tanstack/react-query-devtools'

const queryClient = new QueryClient();

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <ChakraProvider>
      <ErrorBoundary fallback={<ErrorPage />}>
      <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
          <ReactQueryDevtools initialIsOpen={false} />
        </QueryClientProvider>
      </ErrorBoundary>
    </ChakraProvider>
  </React.StrictMode>
);
