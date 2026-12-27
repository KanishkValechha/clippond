package app.clippond.keyboard.stickers

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import java.io.ByteArrayOutputStream
import java.io.File

/** A round face on nothing. */
internal fun face(width: Int, height: Int, color: Int = Color.rgb(250, 190, 40)): Bitmap {
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    val (x, y, r) = Triple(width / 2f, height / 2f, minOf(width, height) * 0.45f)
    Canvas(bitmap).apply {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        drawCircle(x, y, r, paint.apply { this.color = color })
        paint.color = Color.rgb(60, 40, 20)
        drawCircle(x - r * 0.35f, y - r * 0.2f, r * 0.12f, paint)
        drawCircle(x + r * 0.35f, y - r * 0.2f, r * 0.12f, paint)
        drawRect(x - r * 0.4f, y + r * 0.3f, x + r * 0.4f, y + r * 0.42f, paint)
    }
    return bitmap
}

internal fun Bitmap.png(): ByteArray =
    ByteArrayOutputStream().also { compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()

/** The smallest GIF there is, with a size of its own choice in the header and any number of frames. */
internal fun gif(width: Int = 1, height: Int = 1, frames: Int = 2, color: Int = Color.RED): ByteArray {
    fun short(n: Int) = byteArrayOf(n.toByte(), (n shr 8).toByte())
    fun bytes(vararg n: Int) = ByteArray(n.size) { n[it].toByte() }
    val colors = bytes(Color.red(color), Color.green(color), Color.blue(color), 255, 255, 255)
    val head = "GIF89a".toByteArray() + short(width) + short(height) + bytes(0x80, 0, 0) + colors
    val frame = bytes(0x21, 0xF9, 4, 0, 10, 0, 0, 0, 0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0)
    return (0 until frames).fold(head) { all, _ -> all + frame } + bytes(0x3B)
}

internal fun File.with(bytes: ByteArray): File = apply { writeBytes(bytes) }
