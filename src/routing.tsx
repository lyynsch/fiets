import { Outlet, createBrowserRouter } from 'react-router-dom';
import { ErrorPage } from './ErrorPage';
import App from './App';
import { DevicePage } from './device';
import { ProfilePage } from './profile';
import { WorkoutPage } from './workout';

export const router = createBrowserRouter([
  {
    path: '/',
    element: <App />,
    children: [
      {
        path: '',
        element: <Outlet />,
        errorElement: <ErrorPage />,
        children: [
          {
            path: '/device',
            element: <DevicePage />,
          },
          {
            path: '/workout',
            element: <WorkoutPage />,
          },
          {
            path: '/profile',
            element: <ProfilePage />,
          },
        ],
      },
    ],
  },
]);
