package app.clippond.keyboard.clips

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import java.io.File

/** A made-up picture. Another `color` makes another picture. */
fun picture(
    color: Int = Color.BLUE,
    width: Int = 80,
    height: Int = 60,
    format: Bitmap.CompressFormat = Bitmap.CompressFormat.PNG,
    /** The rest is transparent. */
    painted: Float = 1f,
): File {
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    val paint = Paint().apply {
        shader = LinearGradient(0f, 0f, width * 1f, height * 1f, color, Color.WHITE, Shader.TileMode.CLAMP)
    }
    Canvas(bitmap).drawRect(0f, 0f, width * painted, height * 1f, paint)
    return File.createTempFile("picture", null).apply {
        outputStream().use { bitmap.compress(format, 90, it) }
        deleteOnExit()
    }
}
