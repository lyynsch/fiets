import { invoke } from "@tauri-apps/api/tauri";
import "./App.css";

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
  );
}

export default App;
