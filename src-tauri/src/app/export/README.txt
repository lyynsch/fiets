Your Fiets data

workouts/  every workout as a Zwift workout file (.zwo), which Fiets and most training apps
           read. The format has no fixed resistance: such a block is a free ride there.
rides/     every ride recorded on this device as a FIT activity file (.fit), which most
           training sites read, and beside it the whole recording in the format you picked.

The other files hold everything in the format you picked:

profile    your name, weight and FTP
workouts   the library, and the workouts only a plan or a ride has. In CSV, their blocks are in
           workout_blocks and their text cues in workout_cues.
plans      the planned workouts
rides      every ride's summary; "file" names its files in rides/. A ride recorded on another
           device has none: export on that device to get its recording. In CSV, what happened
           during the rides (pauses, intensity changes, intervals skipped, extended, held or
           repeated) is in ride_events; "interval" is the interval's number in the workout.

Units

JSON and XML: a name ending in Ms is milliseconds. Points in time (startedAt, endedAt,
plannedFor, createdAt) are milliseconds since 1970-01-01 UTC. A workout's powers are fractions
of FTP (0.9 is 90 %). In a ride's series, tMs counts from the start with pauses, workoutMs
without them; power is W, cadence rpm, speed km/h, distance m, heartRate bpm.

CSV: the unit is in the column's name. elapsed_s counts from the start with pauses, workout_s
without them. An empty cell means the value isn't known.
