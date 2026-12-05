package dev.fiets

import android.Manifest
import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import androidx.core.content.ContextCompat
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/** Scanning and connecting, from Android 12 (API 31) on. */
private const val BLUETOOTH = "bluetooth"
/** What scanning needs up to Android 11 (API 30). */
private const val LOCATION = "location"

@InvokeArg
class WatchStateArgs {
  lateinit var channel: Channel
}

/**
 * Bluetooth's state and Fiets's access to it, which btleplug doesn't tell on Android
 * (src-tauri/src/app/android.rs calls it). Each command answers `{ state }`: on, off,
 * unknown, unavailable (no adapter) or unauthorized (a permission Bluetooth needs is missing).
 */
@TauriPlugin(
  permissions = [
    Permission(
      strings = [Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT],
      alias = BLUETOOTH
    ),
    Permission(strings = [Manifest.permission.ACCESS_FINE_LOCATION], alias = LOCATION)
  ]
)
class BluetoothPlugin(private val activity: Activity) : Plugin(activity) {
  private var channel: Channel? = null
  private var receiver: BroadcastReceiver? = null

  @Command
  fun state(invoke: Invoke) {
    invoke.resolve(stateObject())
  }

  /** Asks the rider for the permissions Bluetooth needs, unless Fiets has them. */
  @Command
  fun requestAccess(invoke: Invoke) {
    if (hasAccess()) {
      invoke.resolve(stateObject())
    } else {
      requestPermissionForAlias(accessAlias(), invoke, "accessAnswered")
    }
  }

  @PermissionCallback
  fun accessAnswered(invoke: Invoke) {
    invoke.resolve(stateObject())
    channel?.send(stateObject())
  }

  /** Sends the state on the channel each time it changes. A new channel replaces the last. */
  @Command
  fun watchState(invoke: Invoke) {
    channel = invoke.parseArgs(WatchStateArgs::class.java).channel
    if (receiver == null) {
      val stateChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
          channel?.send(stateObject())
        }
      }
      ContextCompat.registerReceiver(
        activity,
        stateChanged,
        IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED),
        ContextCompat.RECEIVER_NOT_EXPORTED
      )
      receiver = stateChanged
    }
    invoke.resolve()
  }

  /** The rider may have allowed Bluetooth in the system settings meanwhile. */
  override fun onResume() {
    channel?.send(stateObject())
  }

  private fun stateObject(): JSObject {
    val state = JSObject()
    state.put("state", state())
    return state
  }

  private fun state(): String {
    val manager = activity.getSystemService(Context.BLUETOOTH_SERVICE) as BluetoothManager?
    val adapter = manager?.adapter ?: return "unavailable"
    if (!hasAccess()) {
      return "unauthorized"
    }
    return when (adapter.state) {
      BluetoothAdapter.STATE_ON -> "on"
      BluetoothAdapter.STATE_OFF,
      BluetoothAdapter.STATE_TURNING_ON,
      BluetoothAdapter.STATE_TURNING_OFF -> "off"
      else -> "unknown"
    }
  }

  private fun hasAccess() = getPermissionState(accessAlias()) == PermissionState.GRANTED

  private fun accessAlias() =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) BLUETOOTH else LOCATION
}
