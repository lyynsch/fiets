package dev.fiets

import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    // Before super.onCreate, which starts the app: btleplug looks up its Java classes from this
    // thread (src-tauri/src/bluetooth/android.rs). WryActivity has loaded the library already.
    initBluetooth()
    super.onCreate(savedInstanceState)
    keepPageClearOfSystemBars()
  }

  /**
   * Android draws the app edge to edge (enforced from Android 15 on), under the status bar, the
   * navigation bar and a display cutout. Padding the content view by them keeps the page, its
   * drawers and dialogs clear of them, and the keyboard's inset keeps a focused field in view.
   * The bars show the window's background, which follows the system's dark mode.
   */
  private fun keepPageClearOfSystemBars() {
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  private external fun initBluetooth()
}
