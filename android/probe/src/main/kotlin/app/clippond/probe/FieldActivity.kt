package app.clippond.probe

import android.annotation.SuppressLint
import android.app.Activity
import android.os.Bundle
import android.os.SystemClock
import android.text.InputType
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
import android.view.WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE
import android.view.inputmethod.EditorInfo
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat

/**
 * One text field of the kind that `-e kind` names, with the keyboard open. Below it stands
 * what is in the field, even for a password, and what else the keyboard did. The kind
 * "page" is a field on a web page, which edits text in its own way.
 */
class FieldActivity : Activity() {
    private class Kind(val type: Int, val options: Int = 0)

    private val kinds = mapOf(
        "text" to Kind(TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE),
        "plain" to Kind(TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS),
        "private" to Kind(
            TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES,
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_DONE,
        ),
        "email" to Kind(TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS, EditorInfo.IME_ACTION_NEXT),
        "web" to Kind(TEXT or InputType.TYPE_TEXT_VARIATION_URI, EditorInfo.IME_ACTION_GO),
        "search" to Kind(TEXT, EditorInfo.IME_ACTION_SEARCH),
        "message" to Kind(TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES, EditorInfo.IME_ACTION_SEND),
        "password" to Kind(TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD, EditorInfo.IME_ACTION_DONE),
        "number" to Kind(InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL, EditorInfo.IME_ACTION_DONE),
        "pin" to Kind(InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD, EditorInfo.IME_ACTION_DONE),
        "phone" to Kind(InputType.TYPE_CLASS_PHONE, EditorInfo.IME_ACTION_DONE),
    )
    var onChange = {}
    private lateinit var has: TextView
    private lateinit var did: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (intent.hasExtra("locked")) setShowWhenLocked(true)
        val name = intent.getStringExtra("kind") ?: "text"
        val field = if (name == "page") page() else field(name, kinds.getValue(name))
        has = TextView(this).apply { id = R.id.has }
        did = TextView(this).apply { id = R.id.did }
        setContentView(
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                fitsSystemWindows = true
                addView(field)
                addView(has)
                addView(did)
            },
        )
        window.setSoftInputMode(SOFT_INPUT_ADJUST_RESIZE or SOFT_INPUT_STATE_ALWAYS_VISIBLE)
        field.requestFocus()
    }

    private fun field(name: String, kind: Kind): View {
        val field = ToldField().apply {
            hint = name
            inputType = kind.type
            imeOptions = kind.options or EditorInfo.IME_FLAG_NO_FULLSCREEN
            setAutofillHints(if (name == "password") View.AUTOFILL_HINT_PASSWORD else View.AUTOFILL_HINT_USERNAME)
            importantForAutofill =
                if (intent.hasExtra("fill")) View.IMPORTANT_FOR_AUTOFILL_YES else View.IMPORTANT_FOR_AUTOFILL_NO
            intent.getStringExtra("start")?.let { setText(it); setSelection(it.length) }
            setOnEditorActionListener { _, action, _ -> did.text = "action $action"; true }
        }
        ViewCompat.setOnReceiveContentListener(field, arrayOf("image/*")) { _, content ->
            val clip = content.clip
            val uri = clip.getItemAt(0).uri ?: return@setOnReceiveContentListener content
            val bytes = contentResolver.openInputStream(uri)!!.use { it.readBytes() }
            did.text = "picture ${clip.description.getMimeType(0)} ${bytes.size}"
            null
        }
        return field
    }

    /** It only shows a page of its own. */
    @SuppressLint("SetJavaScriptEnabled")
    private fun page() = WebView(this).apply {
        settings.javaScriptEnabled = true
        addJavascriptInterface(Page(), "probe")
        webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView, url: String) {
                // A page can't open the keyboard, only a finger on its field.
                for (action in intArrayOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                    val now = SystemClock.uptimeMillis()
                    dispatchTouchEvent(MotionEvent.obtain(now, now, action, width / 2f, height / 2f, 0))
                }
            }
        }
        loadData(PAGE, "text/html", null)
        layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 300)
    }

    private inner class Page {
        @JavascriptInterface
        fun has(text: String) = runOnUiThread { has.text = text }
    }

    private inner class ToldField : EditText(this) {
        override fun onTextChanged(text: CharSequence?, start: Int, before: Int, count: Int) {
            if (!this@FieldActivity::has.isInitialized) return
            onChange()
            has.text = text?.toString()
        }
    }

    private companion object {
        const val TEXT = InputType.TYPE_CLASS_TEXT
        const val PAGE = """<body style="margin:0"><textarea style="width:100%;height:100vh"
            oninput="probe.has(this.value)"></textarea>"""
    }
}
