package org.megi.browser

/**
 * Kotlin host bridge backing Android Surface/MotionEvent/Lifecycle onto Rust `megi_webview::mobile::MobileWebView`.
 */
class MegiWebViewBridge(
    private val widthPx: Int,
    private val heightPx: Int,
    private val devicePixelRatio: Float,
) {
    private var nativeHandle: Long = nativeCreate(widthPx, heightPx, devicePixelRatio)

    fun load(url: String): Boolean = nativeLoad(nativeHandle, url)

    fun onTouch(pointerId: Int, phase: Int, xPx: Float, yPx: Float): Int =
        nativeOnTouch(nativeHandle, pointerId, phase, xPx, yPx)

    fun commitText(text: String): Boolean = nativeCommitText(nativeHandle, text)

    fun onLifecycle(state: Int) = nativeOnLifecycle(nativeHandle, state)

    private external fun nativeCreate(widthPx: Int, heightPx: Int, dpr: Float): Long
    private external fun nativeLoad(handle: Long, url: String): Boolean
    private external fun nativeOnTouch(handle: Long, pointerId: Int, phase: Int, x: Float, y: Float): Int
    private external fun nativeCommitText(handle: Long, text: String): Boolean
    private external fun nativeOnLifecycle(handle: Long, state: Int)

    companion object {
        init {
            System.loadLibrary("megi_webview")
        }
    }
}
