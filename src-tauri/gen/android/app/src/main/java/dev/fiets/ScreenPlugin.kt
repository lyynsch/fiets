package dev.fiets

import android.app.Activity
import android.view.WindowManager
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

/**
 * Keeps the screen on during a ride (src-tauri/src/app/screen.rs decides when, through
 * src-tauri/src/app/android.rs). The window flag holds while Fiets is in front and needs no
 * permission.
 */
@TauriPlugin
class ScreenPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun keepScreenOn(invoke: Invoke) {
    activity.runOnUiThread {
      activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      invoke.resolve()
    }
  }

  @Command
  fun allowScreenOff(invoke: Invoke) {
    activity.runOnUiThread {
      activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      invoke.resolve()
    }
  }
}
