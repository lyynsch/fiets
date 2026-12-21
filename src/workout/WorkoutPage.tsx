import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect } from 'react';
import { Navigate, useSearchParams } from 'react-router-dom';
import { showError } from '@/errors';
import { Page } from '@/layout';
import { useSelectPlannedWorkout } from '@/plan/usePlannedWorkouts';
import { ReadyCard } from './ReadyCard';
import { RideScreen } from './ride/RideScreen';
import { RideSummary } from './RideSummary';
import { useLiveRecording } from './useLiveRecording';
import { useSelectBuiltInWorkout, useSelectedWorkout, useSelectWorkout } from './useWorkoutLibrary';
import { useWorkoutProgress } from './useWorkoutProgress';
import { isRiding } from './workoutProgress.models';

/**
 * The workout page, by what the backend says: riding (the ride screen), a ride that just
 * ended (its summary, until Done), or a workout selected (ready to start). It isn't in the
 * sidebar: Ride in the library or the calendar selects a workout and opens it, so with none
 * selected it goes to the calendar.
 */
export const WorkoutPage = () => {
  const selecting = useSelectFromLink();
  const { data: progress } = useWorkoutProgress();
  const { data: selected, isPending: selectionLoading } = useSelectedWorkout();
  const { data: recording } = useLiveRecording();
  const [lastRide, setLastRide] = useLastRide();
  const riding = isRiding(progress);

  // The ride being recorded, for its summary once it ends.
  useEffect(() => {
    if (riding && recording && recording.recordingId !== lastRide) {
      setLastRide(recording.recordingId);
    }
  }, [riding, recording, lastRide, setLastRide]);

  if (progress && riding) {
    return (
      <RideScreen progress={progress} workout={selected ?? null} recording={recording ?? null} />
    );
  }
  if (lastRide !== null) {
    return <RideSummary recordingId={lastRide} onDone={() => setLastRide(null)} />;
  }
  if (selected) {
    return (
      <Page title="Workout">
        <ReadyCard workout={selected} />
      </Page>
    );
  }
  if (selectionLoading || selecting) {
    return null;
  }
  return <Navigate to="/calendar" replace />;
};

const LAST_RIDE_KEY = ['lastRide'];

/**
 * The recording id of the ride last seen riding here, null once its summary is done. Kept in
 * the query cache, so it outlives leaving the page.
 */
const useLastRide = () => {
  const queryClient = useQueryClient();
  const { data } = useQuery({
    queryKey: LAST_RIDE_KEY,
    queryFn: () => null as string | null,
    staleTime: Infinity,
    gcTime: Infinity,
  });
  const set = useCallback(
    (id: string | null) => queryClient.setQueryData(LAST_RIDE_KEY, id),
    [queryClient]
  );
  return [data ?? null, set] as const;
};

/**
 * Selects what a link to the page names, once: `?plan=<id>` (Ride on a plan in the calendar)
 * that plan's workout, `?workout=<id>` (Ride in the library, Ride again in the calendar) that
 * library workout, `?builtIn=<id>&minutes=<length>` (Ride on a built-in workout) that one made
 * at that length. True until that selection is done.
 */
const useSelectFromLink = () => {
  const [searchParams, setSearchParams] = useSearchParams();
  const selectWorkout = useSelectWorkout();
  const selectPlannedWorkout = useSelectPlannedWorkout();
  const selectBuiltIn = useSelectBuiltInWorkout();
  const planId = searchParams.get('plan');
  const workoutId = searchParams.get('workout');
  const builtInId = searchParams.get('builtIn');
  const minutes = searchParams.get('minutes');

  useEffect(() => {
    if (planId === null && workoutId === null && builtInId === null) {
      return;
    }
    // Once: a reload doesn't select it again.
    setSearchParams({}, { replace: true });
    if (builtInId !== null) {
      selectBuiltIn.mutate(
        { builtInId, minutes: Number(minutes) },
        { onError: (e) => showError('Failed to select the workout', e) }
      );
    } else if (planId !== null) {
      selectPlannedWorkout.mutate(Number(planId), {
        onError: (e) => showError('Failed to select the planned workout', e),
      });
    } else {
      selectWorkout.mutate(Number(workoutId), {
        onError: (e) => showError('Failed to select the workout', e),
      });
    }
  }, [
    planId,
    workoutId,
    builtInId,
    minutes,
    setSearchParams,
    selectWorkout.mutate,
    selectPlannedWorkout.mutate,
    selectBuiltIn.mutate,
  ]);

  return (
    planId !== null ||
    workoutId !== null ||
    builtInId !== null ||
    selectWorkout.isPending ||
    selectPlannedWorkout.isPending ||
    selectBuiltIn.isPending
  );
};
