## Backend Features 

## keep the current bluetooth status (on/off) in state to show it in the frontend
## enable connecting to a heart rate monitor
to properly track the training the heart rate data must also be collected during a workout.
for this a heart rate monitor (hrm) must be connected.

## send monitoring data (heart rate, watt, cadence) from the Bluetooth device to frontend

## store connected devices and make available to frontend

## list available devices (hrm and fmts),
to show a list of available devices we need a list of all that are in range.
the info should include the name, the connection status (whether we are already connected to it).
and if available already the sent data (e.g. heart rate or watts)

## disconnect from currently connected devices
we need to make it possible to remove a  currently connected device

## start scanning for devices, stop scanning etc
allow to start and stopp the bluetooth device scanning. we only need this when we want to interact with 
devices. we don't need to scan when we are not modifying the connected devices.

## use user ftp during workout
a user can set his/her FTP in the app. it should be used as baseline for workouts

## increase/decrease intensity during workout (fixed step or percentage?)
during a workout it should be possible to adapt the base intensity (ftp) to make the workout harder or easier.
either use a fixed value (e.g. +/- 5 watts) or a percentage of the ftp (e.g. 98% or 104%)

## track/store workout data
we want to store the data of the completed workout. we need to store all relevant data:
- workout itself (name, blocks)
- total elapsed time
- used intensity/intensitied, 
- heart rate timeseries
- cadence timeseries
- watts timeseries
- what is missing?

## workout live data
during a workout we need to show (and past) info about the workout.
send workout metadata during running workout to frontend

- total elapsed time, 
- time in current workout block, 
- total time without breaks,
- current intensity, 
- current heart rate, 
- current cadence,
- current watts


## introduce a local db (sqlite)
between workouts and sessions we need to store some data. for this we want to use a local database.
introduce a sqlite database. 

initial schema for: 
- completed workout data (versioned serde) table. contains name of workout and the relevant info during the workout. eg timeseries of the watts and heart rate, pauses, total time, paused time
- available workouts (parsed blocks)
- user data (name weight ftp)

### store workout data locally (database)

### store uploaded workouts locally (database)

### #store user data locally (name, weight, ftp)


## sync with external services (garmin, strava, intervals)
a user should be able to authorize uploading the workouts automatically to a connected service (e.g. garmin, strava or intervals)