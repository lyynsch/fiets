import { Navigate, Outlet, createBrowserRouter } from 'react-router-dom';
import { RouteErrorPage } from './ErrorPage';
import App from './App';
import { CalendarPage } from './calendar';
import { DevicePage } from './device';
import { LibraryPage, WorkoutEditorPage } from './library';
import { DataSettings, PersonalSettings, ProfilePage, SyncSettings } from './profile';
import { WorkoutPage } from './workout';

export const router = createBrowserRouter([
  {
    path: '/',
    element: <App />,
    children: [
      {
        path: '',
        element: <Outlet />,
        errorElement: <RouteErrorPage />,
        children: [
          {
            index: true,
            element: <Navigate to="/calendar" replace />,
          },
          {
            path: '/calendar',
            element: <CalendarPage />,
          },
          {
            path: '/library',
            element: <LibraryPage />,
          },
          {
            path: '/library/new',
            element: <WorkoutEditorPage />,
          },
          {
            path: '/library/:id/edit',
            element: <WorkoutEditorPage />,
          },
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
            children: [
              { index: true, element: <PersonalSettings /> },
              { path: 'sync', element: <SyncSettings /> },
              { path: 'data', element: <DataSettings /> },
            ],
          },
        ],
      },
    ],
  },
]);
