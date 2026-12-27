package app.clippond.keyboard.stickers

import android.animation.ValueAnimator
import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A picture from the store, which moves only while it is on the screen. */
@Composable
internal fun StickerPicture(file: File, side: Dp, modifier: Modifier = Modifier) {
    val pixels = with(LocalDensity.current) { side.roundToPx() }
    val drawable by produceState<Drawable?>(null, file, pixels) {
        value = withContext(Dispatchers.IO) { decodeSmall(file, pixels) }
    }
    var frame by remember { mutableIntStateOf(0) }
    DisposableEffect(drawable) {
        val moving = drawable as? AnimatedImageDrawable
        // Someone who turned animations off in Android doesn't want these either.
        if (moving != null && ValueAnimator.areAnimatorsEnabled()) {
            moving.callback = Redraw { frame++ }
            moving.repeatCount = AnimatedImageDrawable.REPEAT_INFINITE
            moving.start()
        }
        onDispose {
            moving?.stop()
            moving?.callback = null
        }
    }
    Spacer(
        modifier.drawBehind {
            // Reading it is what draws the next frame.
            frame
            drawable?.run {
                val scale = minOf(size.width / intrinsicWidth, size.height / intrinsicHeight)
                val (width, height) = intrinsicWidth * scale to intrinsicHeight * scale
                val (left, top) = (size.width - width) / 2 to (size.height - height) / 2
                setBounds(left.toInt(), top.toInt(), (left + width).toInt(), (top + height).toInt())
                draw(drawContext.canvas.nativeCanvas)
            }
        },
    )
}

/** No larger than it is shown. Null if the file broke since it was added. */
private fun decodeSmall(file: File, side: Int): Drawable? = try {
    ImageDecoder.decodeDrawable(ImageDecoder.createSource(file)) { decoder, info, _ ->
        val scale = side / maxOf(info.size.width, info.size.height).toFloat()
        if (scale < 1) {
            decoder.setTargetSize(
                (info.size.width * scale).toInt().coerceAtLeast(1),
                (info.size.height * scale).toInt().coerceAtLeast(1),
            )
        }
    }
} catch (_: IOException) {
    null
}

private class Redraw(private val draw: () -> Unit) : Drawable.Callback {
    private val main = Handler(Looper.getMainLooper())

    override fun invalidateDrawable(who: Drawable) = draw()

    override fun scheduleDrawable(who: Drawable, what: Runnable, time: Long) {
        main.postAtTime(what, who, time)
    }

    override fun unscheduleDrawable(who: Drawable, what: Runnable) = main.removeCallbacks(what, who)
}
