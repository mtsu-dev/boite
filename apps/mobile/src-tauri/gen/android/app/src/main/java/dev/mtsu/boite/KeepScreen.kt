package dev.mtsu.boite

import android.app.Activity
import android.view.WindowManager
import android.webkit.WebView
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

/**
 * Keeps the screen lit while the open conversation works, when the page's
 * switch is on (`lib/keep-screen-on.svelte.ts`): Android's WebView grants no
 * Screen Wake Lock, so the window's keep-screen-on flag does it. Served as
 * `window.BoiteScreen`, a message port Android injects only into the app's own
 * origin and heeds only from its main frame: an HTML view framed in the chat
 * cannot reach it. Android applies the flag only while this window is in
 * front, and the page lets it go when it hides.
 */
class KeepScreen(private val activity: Activity, private val webView: WebView) {
  fun attach() {
    if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) return
    WebViewCompat.addWebMessageListener(webView, "BoiteScreen", setOf(AppUpdates.ORIGIN)) { _, message, _, isMainFrame, _ ->
      if (!isMainFrame) return@addWebMessageListener
      // This runs on the UI thread, where the window's flags are set.
      when (message.data) {
        "on" -> activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        "off" -> activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      }
    }
  }
}
