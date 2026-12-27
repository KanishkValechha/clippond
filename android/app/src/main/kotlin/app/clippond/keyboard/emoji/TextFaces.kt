package app.clippond.keyboard.emoji

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.clippond.R

/** A mood and the faces for it, all in common use for many years. */
internal enum class Mood(@param:StringRes val title: Int, vararg val faces: String) {
    SHRUG(R.string.face_shrug, "¯\\_(ツ)_/¯", "┐(´д`)┌", "ʅ(°_°)ʃ"),
    HAPPY(R.string.face_happy, "(◕‿◕)", "(^_^)", "(｡◕‿◕｡)", "ヽ(•‿•)ノ", "(๑˃ᴗ˂)ﻭ", "\\(^o^)/", "(✿◠‿◠)"),
    LOVE(R.string.face_love, "(♥_♥)", "(づ｡◕‿‿◕｡)づ", "(っ˘з(˘⌣˘)", "♡(˃͈ દ ˂͈ ༶ )", "(*^3^)/~♡"),
    HUG(R.string.face_hug, "(づ￣ ³￣)づ", "⊂(◉‿◉)つ", "(っ◕‿◕)っ"),
    WINK(R.string.face_wink, "(^_~)", "( ͡° ͜ʖ ͡°)", "(¬‿¬)", "(•̀ᴗ•́)و"),
    COOL(R.string.face_cool, "(⌐■_■)", "(•_•)", "ᕕ( ᐛ )ᕗ", "ᕙ(⇀‸↼‶)ᕗ", "ᕦ(ò_óˇ)ᕤ"),
    MAGIC(R.string.face_magic, "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "(∩｀-´)⊃━☆ﾟ.*･｡ﾟ"),
    ANIMAL(R.string.face_animal, "ʕ•ᴥ•ʔ", "(=^･ω･^=)", "=^..^=", "(・⊝・)", "U・ᴥ・U", "<(\")", "@( * O * )@"),
    MUSIC(R.string.face_music, "♪┏(・o･)┛♪", "(~˘▾˘)~", "d(^_^)b"),
    SAD(R.string.face_sad, "(╥﹏╥)", "ಥ_ಥ", "(T_T)", "(ಥ﹏ಥ)", "(._.)", "(ᵕ﹏ᵕ)"),
    ANGRY(R.string.face_angry, "ಠ_ಠ", "(ಠ益ಠ)", "(ノಠ益ಠ)ノ", "(╬ಠ益ಠ)", "(¬_¬)", "(-_-)"),
    TABLE(R.string.face_table, "(╯°□°)╯︵ ┻━┻", "┬─┬ノ( º _ ºノ)", "┻━┻ ︵ヽ(`Д´)ﾉ︵ ┻━┻"),
    SURPRISED(R.string.face_surprised, "(⊙_⊙)", "(°o°)", "Σ(°△°)", "(O_O)", "⊙﹏⊙"),
    SHY(R.string.face_shy, "(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "(〃▽〃)", "(・_・;)", "(^_^;)"),
    TIRED(R.string.face_tired, "(－_－) zzZ", "(=_=)", "(x_x)"),
    ;
}

@Composable
internal fun FacesPage(onType: (String) -> Unit) {
    LazyVerticalGrid(
        GridCells.Adaptive(108.dp),
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 4.dp),
    ) {
        for (mood in Mood.entries) {
            items(mood.faces.asList(), span = { GridItemSpan(if (it.length > 13) minOf(2, maxLineSpan) else 1) }) { face ->
                FaceKey(face, stringResource(mood.title)) { onType(face) }
            }
        }
    }
}

@Composable
private fun FaceKey(face: String, mood: String, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(
        Modifier
            .heightIn(min = 48.dp)
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            // Read out loud, the face itself would be a row of brackets.
            .clearAndSetSemantics {
                contentDescription = mood
                role = Role.Button
                onClick { onClick(); true }
            }
            .padding(horizontal = 6.dp),
        Alignment.Center,
    ) {
        BasicText(
            face,
            maxLines = 1,
            softWrap = false,
            autoSize = TextAutoSize.StepBased(minFontSize = 8.sp, maxFontSize = 17.sp),
            color = { colors.onSurface },
        )
    }
}
