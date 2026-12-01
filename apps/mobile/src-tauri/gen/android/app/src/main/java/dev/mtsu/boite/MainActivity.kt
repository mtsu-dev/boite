package dev.mtsu.boite

import android.os.Bundle
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    // The page says when its first screen is on the glass. Android then logs
    // "Fully drawn" with the time since launch, the number `am start -W` and
    // the Play vitals report as time to full display.
    webView.addJavascriptInterface(PageSignals(), "BoiteAndroid")
    AppUpdates(this, webView).attach()
  }

  private inner class PageSignals {
    @JavascriptInterface
    fun ready() {
      runOnUiThread { reportFullyDrawn() }
    }

    // The page answers Back itself (lib/android-back.ts). With nothing left to
    // close, the app goes to the background as Android's own Back does, and
    // the page stays loaded for the next launch.
    @JavascriptInterface
    fun leave() {
      runOnUiThread { moveTaskToBack(true) }
    }

    // The page keeps the screen lit while the open conversation works, when its
    // switch is on (lib/keep-screen-on.svelte.ts): the WebView grants no screen
    // wake lock, so the window's flag does it. Android applies the flag only
    // while this window is in front, and the page lets it go when it hides.
    @JavascriptInterface
    fun keepScreenOn(on: Boolean) {
      runOnUiThread {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      }
    }
  }
}
