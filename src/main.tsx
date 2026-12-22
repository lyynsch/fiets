import React from 'react';
import ReactDOM from 'react-dom/client';
import '@fontsource-variable/plus-jakarta-sans';
import './styles.css';
import { ErrorBoundary } from 'react-error-boundary';

import { Provider } from '@/components/ui/provider';
import { RouterProvider } from 'react-router-dom';
import { BoundaryErrorPage } from './ErrorPage';
import { router } from './routing';

import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { ReactQueryDevtools } from '@tanstack/react-query-devtools';

const queryClient = new QueryClient();

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <Provider>
      <ErrorBoundary FallbackComponent={BoundaryErrorPage}>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
          <ReactQueryDevtools initialIsOpen={false} />
        </QueryClientProvider>
      </ErrorBoundary>
    </Provider>
  </React.StrictMode>
);
