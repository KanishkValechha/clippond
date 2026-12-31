package app.clippond.keyboard.look

import androidx.core.graphics.ColorUtils
import app.clippond.keyboard.settings.Accent
import kotlin.random.Random

/** All colours made from this one, for the same keys. */
fun Colors.recoloured(accent: Accent, dark: Boolean): Colors {
    val vivid = if (accent == Accent.GREY) 0f else 1f
    return recoloured(accent.hue, accent.hue, vivid, dark)
}

/** Colours that nobody chose, but that go together. */
fun Colors.surprise(random: Random = Random): Colors {
    val hue = random.nextFloat() * 360
    val away = listOf(0f, 30f, 150f, 180f, 210f).random(random)
    val dark = random.nextInt(3) > 0
    val new = recoloured(hue, hue + away, 0.6f + 1.8f * random.nextFloat(), dark, random.nextFloat())
    if (random.nextBoolean()) return new
    // The keys let some of a background through that changes on its way down.
    val lower = hsl(hue + listOf(-60f, 60f).random(random), 0.55f, if (dark) 0.2f else 0.78f)
    val glass = { white: Int -> ColorUtils.setAlphaComponent(WHITE, if (dark) white else white * 5) }
    return new.copy(
        background = readable(new.background, new.ink, 11.0),
        lower = readable(lower, new.ink, 11.0),
        key = glass(30),
        other = glass(15),
    ).readable()
}

/** With everything on the keys easy to read, and a press easy to see. */
fun Colors.readable(letters: Double = 7.0, rest: Double = 4.5): Colors {
    // A see-through key looks different at the top and at the bottom.
    fun ends(key: Int) = listOf(background, lower).map { ColorUtils.compositeColors(key, it) }
    // If the two are so different that nothing can be read on both, it can't stay see-through.
    fun fixed(key: Int) =
        if (maxOf(weakest(WHITE, ends(key)), weakest(BLACK, ends(key))) >= 4.5) key else ColorUtils.compositeColors(key, background)
    val key = fixed(key)
    val other = fixed(other)
    val enter = fixed(enter)
    return copy(
        key = key,
        other = other,
        enter = enter,
        ink = readable(ink, ends(key), letters),
        quiet = readable(quiet, ends(key), rest),
        pressed = readable(pressed, ends(key), 1.25),
        otherInk = readable(otherInk, ends(other), rest),
        onEnter = readable(onEnter, ends(enter), rest),
        icons = readable(icons, background, rest),
    )
}

/** `vivid` is 0 for greys. `nearer` to 1 is less dark, or less light. */
private fun Colors.recoloured(hue: Float, accentHue: Float, vivid: Float, dark: Boolean, nearer: Float = 0f): Colors {
    val shift = if (dark) 0.12f * nearer else -0.14f * nearer
    fun of(strength: Float, light: Float) = hsl(hue, (strength * vivid).coerceAtMost(1f), light)
    val background = if (dark) of(0.30f, 0.09f + shift) else of(0.42f, 0.88f + shift)
    val accent = hsl(accentHue, 0.72f * vivid.coerceAtMost(1f), if (dark) 0.76f else 0.34f)
    val onAccent = readable(hsl(accentHue, 0.5f * vivid.coerceAtMost(1f), if (dark) 0.1f else 0.98f), accent, 4.5)
    val ink = if (dark) of(0.25f, 0.94f) else of(0.45f, 0.12f)
    val quiet = if (dark) of(0.18f, 0.74f) else of(0.25f, 0.34f)
    return Colors(
        background = background,
        // Some hues are brighter than others.
        key = readable(if (dark) of(0.22f, 0.19f + shift) else of(0.60f, 0.98f + shift / 3), ink, 7.5),
        other = if (dark) of(0.25f, 0.14f + shift) else of(0.36f, 0.79f + shift),
        pressed = if (dark) of(0.28f, 0.36f + shift) else of(0.45f, 0.70f + shift),
        ink = ink,
        quiet = quiet,
        accent = accent,
        onAccent = onAccent,
        style = style,
    ).readable()
}

private fun hsl(hue: Float, strength: Float, light: Float) =
    ColorUtils.HSLToColor(floatArrayOf((hue + 360) % 360, strength, light))

private val Accent.hue get() = when (this) {
    Accent.BLUE -> 218f
    Accent.TEAL -> 187f
    Accent.GREEN -> 142f
    Accent.ORANGE -> 26f
    Accent.PINK -> 335f
    Accent.PURPLE -> 266f
    Accent.GREY -> 220f
}
