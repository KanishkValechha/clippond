package app.clippond.keyboard.themes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clippond.R
import app.clippond.ui.Quiet
import kotlin.math.ceil
import kotlin.math.roundToInt

/** A colour as people think of it. Grey still knows its hue, so that the sliders don't jump. */
private data class Mix(val hue: Float, val strength: Float, val light: Float, val solid: Float) {
    val colour get() = Color.hsv(hue, strength, light, solid).toArgb()

    companion object {
        fun of(colour: Int): Mix {
            val hsv = FloatArray(3).also { android.graphics.Color.colorToHSV(colour, it) }
            return Mix(hsv[0], hsv[1], hsv[2], Color(colour).alpha)
        }
    }
}

/** Sliders that show where they lead, the colours of the theme to pick from, and the number for those who have one. */
@Composable
fun ColourPicker(colour: Int, seeThrough: Boolean, used: List<Int>, onColour: (Int) -> Unit) {
    var mix by remember { mutableStateOf(Mix.of(colour)) }
    // Something else changed it.
    if (mix.colour != colour) mix = Mix.of(colour)
    fun change(new: Mix) {
        mix = new
        onColour(new.colour)
    }
    Column(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(4.dp)) {
        val full = Color.hsv(mix.hue, mix.strength, mix.light)
        ColourSlider(R.string.theme_hue, mix.hue / 360, RAINBOW, "${mix.hue.roundToInt()}°") {
            change(mix.copy(hue = (it * 360).coerceAtMost(359.9f)))
        }
        ColourSlider(
            R.string.theme_strength, mix.strength,
            listOf(Color.hsv(mix.hue, 0f, mix.light), Color.hsv(mix.hue, 1f, mix.light)),
        ) { change(mix.copy(strength = it)) }
        ColourSlider(
            R.string.theme_light, mix.light,
            listOf(Color.Black, Color.hsv(mix.hue, mix.strength, 1f)),
        ) { change(mix.copy(light = it)) }
        if (seeThrough) {
            ColourSlider(R.string.theme_solid, mix.solid, listOf(full.copy(alpha = 0f), full)) {
                change(mix.copy(solid = it))
            }
        }
        Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            HexField(colour) { change(Mix.of(it).copy(solid = mix.solid)) }
            Row(Modifier.weight(1f)) {
                used.filter { it.hex != colour.hex }.take(USED).forEach { other ->
                    Patch(other, stringResource(R.string.theme_use_colour, other.hex), Modifier.weight(1f)) {
                        change(Mix.of(other).copy(solid = mix.solid))
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ColourSlider(
    name: Int, at: Float, track: List<Color>, value: String = "${(at * 100).roundToInt()}%", onChange: (Float) -> Unit,
) {
    val label = stringResource(name)
    val state = remember { SliderState(at) }
    state.value = at
    // The slider starts on the right where people read from there.
    val colours = if (LocalLayoutDirection.current == LayoutDirection.Rtl) track.reversed() else track
    Column {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Quiet(label)
            Quiet(value)
        }
        Slider(
            state, onChange,
            Modifier.height(36.dp).semantics {
                contentDescription = label
                stateDescription = value
            },
            thumb = {
                Box(Modifier.size(26.dp).background(Color.White, CircleShape).border(1.dp, Color(0x55000000), CircleShape))
            },
            track = {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(14.dp)
                        .clip(CircleShape)
                        .chequered()
                        .background(Brush.horizontalGradient(colours))
                        .border(1.dp, MaterialTheme.colorScheme.outlineVariant, CircleShape),
                )
            },
        )
    }
}

/** Written as on the web. It changes the colour once it is one. */
@Composable
private fun HexField(colour: Int, onColour: (Int) -> Unit) {
    var typed by remember(colour) { mutableStateOf(colour.hex) }
    OutlinedTextField(
        typed,
        { new ->
            typed = new.take(7)
            HEX.matchEntire(typed)?.let { onColour(it.groupValues[1].toInt(16) or (0xFF shl 24)) }
        },
        // As wide as a code is, in whatever size the phone shows text. Android enlarges small sizes more, so
        // this starts from the size of a letter.
        Modifier.width(with(LocalDensity.current) { 16.sp.toDp() } * 5.75f + 32.dp),
        label = { Text(stringResource(R.string.theme_hex)) },
        textStyle = LocalTextStyle.current.copy(textDirection = TextDirection.Ltr),
        singleLine = true,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false),
    )
}

/** One colour to tap. */
@Composable
private fun Patch(colour: Int, name: String, modifier: Modifier, onChoose: () -> Unit) {
    Box(
        modifier
            .height(48.dp)
            .clip(CircleShape)
            .selectable(false, role = Role.Button, onClick = onChoose)
            .semantics { contentDescription = name },
        Alignment.Center,
    ) { Dot(colour, 28) }
}

/** The colours of a part next to each other. The chosen one is open for changes below. */
@Composable
fun ColourTabs(colours: List<Pair<String, Int>>, chosen: Int, onChoose: (Int) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth().padding(8.dp)) {
        colours.forEachIndexed { i, (name, colour) ->
            Column(
                Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(14.dp))
                    .background(if (i == chosen) scheme.surfaceContainerHighest else Color.Transparent)
                    .selectable(i == chosen, role = Role.Tab) { onChoose(i) }
                    .padding(horizontal = 4.dp, vertical = 8.dp),
                Arrangement.spacedBy(4.dp),
                Alignment.CenterHorizontally,
            ) {
                Dot(colour, 36)
                val style = MaterialTheme.typography.labelMedium
                Text(name, maxLines = 1, style = style, autoSize = TextAutoSize.StepBased(8.sp, style.fontSize))
            }
        }
    }
}

@Composable
private fun Dot(colour: Int, size: Int) {
    Box(
        Modifier
            .size(size.dp)
            .clip(CircleShape)
            .chequered()
            .background(Color(colour))
            .border(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.5f), CircleShape),
    )
}

/** Shows through where a colour lets it. */
private fun Modifier.chequered() = drawBehind {
    val side = 5.dp.toPx()
    drawRect(Color.White)
    for (x in 0 until ceil(size.width / side).toInt()) {
        for (y in 0 until ceil(size.height / side).toInt()) {
            if ((x + y) % 2 == 0) drawRect(Color.LightGray, Offset(x * side, y * side), Size(side, side))
        }
    }
}

private val Int.hex get() = "#%06X".format(this and 0xFFFFFF)
private val HEX = Regex("#?([0-9a-fA-F]{6})")
private val RAINBOW = (0..12).map { Color.hsv((it * 30f).coerceAtMost(359.9f), 1f, 1f) }
private const val USED = 4
