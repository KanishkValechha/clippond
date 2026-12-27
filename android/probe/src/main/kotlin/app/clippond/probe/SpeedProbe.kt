package app.clippond.probe

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.WindowInsets
import android.view.WindowInsetsController
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Measures the chosen keyboard, whoever made it, as another app sees it. `e2e/measure.py` runs it:
 *
 *     -e do type -e keys <x,y;x,y;...>   ms from lifting the finger until the text is in the field
 *     -e do show -e times <n>            ms from asking for the keyboard until it covers the app
 */
class SpeedProbe : Instrumentation() {
    private lateinit var asked: Bundle

    override fun onCreate(arguments: Bundle) {
        super.onCreate(arguments)
        asked = arguments
        start()
    }

    override fun onStart() {
        val field = startActivitySync(
            Intent(context, FieldActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK).putExtra("kind", "text"),
        ) as FieldActivity
        SystemClock.sleep(2000)
        val took = when (asked.getString("do")) {
            "type" -> type(field, asked.getString("keys")!!.split(';').map { it.split(',').map(String::toFloat) })
            "show" -> show(field, asked.getString("times")!!.toInt())
            else -> error("type or show?")
        }
        finish(Activity.RESULT_OK, Bundle().apply { putString("ms", took.joinToString(" ") { "%.1f".format(it) }) })
    }

    private fun type(field: FieldActivity, keys: List<List<Float>>): List<Double> {
        val changes = ArrayBlockingQueue<Long>(1)
        field.onChange = { changes.offer(System.nanoTime()) }
        return keys.map { (x, y) ->
            changes.clear()
            val down = SystemClock.uptimeMillis()
            touch(MotionEvent.ACTION_DOWN, down, x, y)
            // About as long as a quick typist holds a key.
            SystemClock.sleep(50)
            val lifted = System.nanoTime()
            touch(MotionEvent.ACTION_UP, down, x, y)
            val changed = changes.poll(2, TimeUnit.SECONDS) ?: error("the text didn't change")
            SystemClock.sleep(80)
            (changed - lifted) / 1e6
        }
    }

    private fun touch(action: Int, down: Long, x: Float, y: Float) {
        val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
        event.source = InputDevice.SOURCE_TOUCHSCREEN
        uiAutomation.injectInputEvent(event, false)
    }

    private fun show(field: FieldActivity, times: Int): List<Double> {
        val seen = ArrayBlockingQueue<Long>(1)
        var wanted = false
        val root = field.window.decorView
        runOnMainSync {
            root.setOnApplyWindowInsetsListener { view, insets ->
                if (insets.isVisible(WindowInsets.Type.ime()) == wanted) seen.offer(System.nanoTime())
                view.onApplyWindowInsets(insets)
            }
        }
        fun turn(on: Boolean): Double {
            wanted = on
            seen.clear()
            var asked = 0L
            runOnMainSync {
                asked = System.nanoTime()
                val insets: WindowInsetsController = root.windowInsetsController!!
                if (on) insets.show(WindowInsets.Type.ime()) else insets.hide(WindowInsets.Type.ime())
            }
            val changed = seen.poll(5, TimeUnit.SECONDS) ?: error("the keyboard didn't come or go")
            SystemClock.sleep(400)
            return (changed - asked) / 1e6
        }
        return List(times) {
            turn(on = false)
            turn(on = true)
        }
    }
}
