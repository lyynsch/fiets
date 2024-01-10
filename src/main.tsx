import React from 'react';
import ReactDOM from 'react-dom/client';
import './styles.css';
import { ChakraProvider } from '@chakra-ui/react';
import { ErrorBoundary } from 'react-error-boundary';

import { RouterProvider } from 'react-router-dom';
import { ErrorPage } from './ErrorPage';
import { router } from './routing';

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <ChakraProvider>
      <ErrorBoundary fallback={<ErrorPage />}>
        <RouterProvider router={router} />
      </ErrorBoundary>
    </ChakraProvider>
  </React.StrictMode>
);
