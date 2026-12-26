package app.clippond.probe

import android.app.Activity
import android.app.Instrumentation
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.net.Uri
import android.os.Bundle
import android.os.PersistableBundle
import android.util.Base64
import org.json.JSONObject

/**
 * Reads and sets the clipboard of a test phone from the background, which Android
 * allows a test that borrows the rights of the shell. `e2e/` runs it with
 * `am instrument` and one of these:
 *
 *     -e do read
 *     -e do text -e text <base64> [-e sensitive true]
 *     -e do picture -e uri <content URI of a PNG>
 */
class ClipboardProbe : Instrumentation() {
    private lateinit var asked: Bundle

    override fun onCreate(arguments: Bundle) {
        super.onCreate(arguments)
        asked = arguments
        start()
    }

    override fun onStart() {
        uiAutomation.adoptShellPermissionIdentity("android.permission.READ_CLIPBOARD_IN_BACKGROUND")
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        val answer = Bundle()
        when (asked.getString("do")) {
            "read" -> answer.putString("clip", encode(describe(clipboard.primaryClip)))
            "text" -> clipboard.setPrimaryClip(text(asked.getString("text")!!, "sensitive" in asked.keySet()))
            "picture" -> clipboard.setPrimaryClip(picture(Uri.parse(asked.getString("uri"))))
            else -> error("read, text or picture?")
        }
        finish(Activity.RESULT_OK, answer)
    }

    private fun text(encoded: String, sensitive: Boolean) =
        ClipData.newPlainText("test", String(Base64.decode(encoded, Base64.DEFAULT))).apply {
            description.extras = PersistableBundle().apply {
                putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, sensitive)
            }
        }

    private fun picture(uri: Uri) = ClipData("test", arrayOf("image/png"), ClipData.Item(uri))

    private fun describe(clip: ClipData?): JSONObject {
        val item = clip?.getItemAt(0) ?: return JSONObject()
        return JSONObject()
            .put("text", item.text?.toString())
            .put("uri", item.uri?.toString())
            .put("image", item.uri?.let(::sizeOfPng))
            .put("id", clip.description.extras?.getString("app.clippond.id"))
    }

    /** Null if it is no PNG. Only the app that reads the clipboard may open it. */
    private fun sizeOfPng(uri: Uri): Int? {
        val bytes = context.contentResolver.openInputStream(uri)!!.use { it.readBytes() }
        return bytes.size.takeIf { bytes.decodeToString(1, 4) == "PNG" }
    }

    /** On one line, whatever is in it. */
    private fun encode(answer: JSONObject) = Base64.encodeToString("$answer".toByteArray(), Base64.NO_WRAP)
}
