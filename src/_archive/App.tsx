// import { invoke } from '@tauri-apps/api/tauri';
// import './App.css';
// import { useCallback, useEffect, useState } from 'react';
// import { Event, listen } from '@tauri-apps/api/event';

// const Power = () => {
//   const [power, setPower] = useState(0);

//   const increase = useCallback(() => {
//     if (power >= 300) {
//       return;
//     }

//     const target = power + 10;

//     invoke('set_target_power', { power: target })
//       .then(() => setPower(target))
//       .catch(() => console.error('[increase] failed to set target power'));
//   }, [power, setPower]);

//   const decrease = useCallback(() => {
//     if (power === 0) {
//       return;
//     } else if (power < 0) {
//       setPower(0);
//       return;
//     }

//     const target = power - 10;

//     invoke('set_target_power', { power: target })
//       .then(() => setPower(target))
//       .catch((e) => console.error('[decrease] failed to set target power', JSON.stringify(e)));
//   }, [power, setPower]);

//   return (
//     <div style={{ display: 'flex', flexDirection: 'column', rowGap: '8px' }}>
//       <h1>Power</h1>
//       <div style={{ display: 'flex', columnGap: '8px' }}>
//         <button onClick={() => increase()}>Increase</button>
//         <button onClick={() => decrease()}>Decrease</button>
//       </div>
//     </div>
//   );
// };

// const DataReceiver = () => {
//   async function start() {
//     console.log('Start listening.');
//     await invoke('start_emit_ibd');
//   }

//   async function stop() {
//     console.log('Stop listening.');
//     await invoke('stop_emit_ibd');
//   }

//   useEffect(() => {
//     listen('indoor_bike_data', (e: Event<any>) => {
//       console.log(JSON.stringify(e.payload));
//     });
//   }, []);

//   return (
//     <div style={{ display: 'flex', flexDirection: 'column', rowGap: '8px' }}>
//       <h1>Data receiver</h1>
//       <div style={{ display: 'flex', columnGap: '8px' }}>
//         <button onClick={async () => await start()}>Start</button>
//         <button onClick={async () => await stop()}>Stop</button>
//       </div>
//     </div>
//   );
// };

// function App() {
//   async function retry() {
//     await invoke('retry_create_context');
//   }

//   return (
//     <div style={{ display: 'flex', flexDirection: 'column', rowGap: '8px' }}>
//       <div style={{ display: 'flex', columnGap: '8px' }}>
//         <button onClick={async () => await retry()}>Retry</button>
//       </div>
//       <DataReceiver />
//       <Power />
//     </div>
//   );
// }

// export default App;
