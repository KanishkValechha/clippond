package app.clippond.keyboard.keys

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Rect
import android.os.Bundle
import android.view.MotionEvent
import android.view.View
import androidx.core.view.ViewCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.customview.widget.ExploreByTouchHelper
import kotlin.math.roundToInt

/** Draws the keys and passes every finger on to [Fingers]. */
@SuppressLint("ViewConstructor")
class KeysView(context: Context, private val painter: KeyPainter, private val fingers: Fingers) : View(context) {
    private var board: Board? = null
    private lateinit var names: KeyNames
    private var down: PlacedKey? = null
    private val spoken = SpokenKeys()

    /** Types a key for somebody who can't see where it is. */
    var onSpokenTap: (PlacedKey) -> Unit = {}
    var onSpokenLongPress: (PlacedKey) -> Unit = {}

    /** An edit key that stays on, such as "Select". */
    var lit: (Key) -> Boolean = { false }

    init {
        ViewCompat.setAccessibilityDelegate(this, spoken)
        isHapticFeedbackEnabled = true
    }

    fun show(new: Board, newNames: KeyNames) {
        val moved = new !== board
        board = new
        names = newNames
        fingers.board = new
        if (moved) {
            down = null
            if (new.height.roundToInt() != height || new.width.roundToInt() != width) requestLayout()
        }
        spoken.invalidateRoot()
        invalidate()
    }

    fun keyAt(x: Float, y: Float) = board?.keys?.firstOrNull { it.has(x, y) }?.key

    fun press(key: PlacedKey?) {
        if (down === key) return
        down = key
        invalidate()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) = setMeasuredDimension(
        board?.width?.roundToInt() ?: 0,
        board?.height?.roundToInt() ?: 0,
    )

    override fun onDraw(canvas: Canvas) {
        board?.keys?.forEach { painter.draw(canvas, it, names, it === down, lit(it.key)) }
    }

    // A tap is worked out by Fingers, and TalkBack goes through SpokenKeys.
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (board == null) return false
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                // Otherwise Android waits for the next frame and guesses where the finger will be by then.
                // At the end of a drawn word that can be the next key.
                requestUnbufferedDispatch(event)
                val i = event.actionIndex
                fingers.down(event.getPointerId(i), event.getX(i), event.getY(i), event.eventTime)
            }
            MotionEvent.ACTION_MOVE -> for (i in 0 until event.pointerCount) {
                val id = event.getPointerId(i)
                // If we were busy there are several, and all of them matter for a drawn word.
                for (h in 0 until event.historySize) {
                    fingers.move(id, event.getHistoricalX(i, h), event.getHistoricalY(i, h), event.getHistoricalEventTime(h))
                }
                fingers.move(id, event.getX(i), event.getY(i), event.eventTime)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val i = event.actionIndex
                fingers.lastPoint(event.getPointerId(i), event.getX(i), event.getY(i), event.eventTime)
                fingers.up(event.getPointerId(i))
            }
            MotionEvent.ACTION_CANCEL -> fingers.cancel()
        }
        return true
    }

    override fun dispatchHoverEvent(event: MotionEvent) =
        spoken.dispatchHoverEvent(event) || super.dispatchHoverEvent(event)

    /** Makes each key something that TalkBack can find and press. */
    private inner class SpokenKeys : ExploreByTouchHelper(this@KeysView) {
        private val keys get() = board?.keys.orEmpty()

        override fun getVirtualViewAt(x: Float, y: Float): Int {
            val found = board?.at(x, y) ?: return INVALID_ID
            return keys.indexOf(found)
        }

        override fun getVisibleVirtualViews(ids: MutableList<Int>) {
            keys.forEachIndexed { i, key -> if (key.key.look != Look.HIDDEN) ids += i }
        }

        // Android still wants the bounds within the parent.
        @Suppress("DEPRECATION")
        override fun onPopulateNodeForVirtualView(id: Int, node: AccessibilityNodeInfoCompat) {
            val key = keys.getOrNull(id)
            node.setBoundsInParent(
                if (key == null) Rect(0, 0, 1, 1)
                else Rect(key.left.toInt(), key.top.toInt(), key.right.toInt(), key.bottom.toInt()),
            )
            node.contentDescription = key?.let { names.spoken(it.key) }.orEmpty()
            node.className = "android.inputmethodservice.Keyboard\$Key"
            node.isTextEntryKey = key?.key?.does is Does.Type
            node.addAction(AccessibilityNodeInfoCompat.ACTION_CLICK)
            val offersLanguages = key?.key?.does == Does.Space || key?.key?.does == Does.NextLanguage
            if (offersLanguages || key?.key?.more.orEmpty().isNotEmpty()) {
                node.addAction(AccessibilityNodeInfoCompat.ACTION_LONG_CLICK)
            }
        }

        override fun onPerformActionForVirtualView(id: Int, action: Int, arguments: Bundle?): Boolean {
            val key = keys.getOrNull(id) ?: return false
            when (action) {
                AccessibilityNodeInfoCompat.ACTION_CLICK -> onSpokenTap(key)
                AccessibilityNodeInfoCompat.ACTION_LONG_CLICK -> onSpokenLongPress(key)
                else -> return false
            }
            return true
        }
    }
}
