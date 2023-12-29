import { invoke } from "@tauri-apps/api/tauri";
import "./App.css";
import { useEffect } from "react";
import { Event, listen } from "@tauri-apps/api/event";

const DataReceiver = () => {
  async function start() {
    console.log("Start listening.");
    await invoke("start_emit_ibd");
  }

  async function stop() {
    console.log("Stop listening.");
    await invoke("stop_emit_ibd");
  }

  useEffect(() => {
    listen('indoor_bike_data', (e: Event<any>) => {
      console.log(JSON.stringify(e.payload));
    });
  }, []);

  return (
    <div style={{display: 'flex', flexDirection:'column', rowGap: '8px'}}>
      <h1>
        Data receiver.
      </h1>
      <div style={{display: 'flex', columnGap: '8px'}}>
        <button onClick={async () => await start()}>
          Start
        </button>
        <button onClick={async () => await stop()}>
          Stop
        </button>
      </div>
    </div>
  );
}

function App() {
  async function connect() {
    await invoke("connect_fms");
  }
  
  async function disconnect() {
    await invoke("disconnect_fms");
  }
  
  async function subscribe() {
    await invoke("subscribe_ibd");
  }

  async function unsubscribe() {
    await invoke("unsubscribe_ibd");
  }
  

  return (
    <div style={{display: 'flex', flexDirection:'column', rowGap: '8px'}}>
      <div style={{display: 'flex', columnGap: '8px'}}>
        <button onClick={async () => await connect()}>
          Connect
        </button>
        <button onClick={async () => await disconnect()}>
          Disconnect
        </button>
        <button onClick={async () => await subscribe()}>
          Subscribe
        </button>
        <button onClick={async () => await unsubscribe()}>
          Unsubscribe
        </button>
      </div>
      <DataReceiver/>
    </div>
  );
}

export default App;
