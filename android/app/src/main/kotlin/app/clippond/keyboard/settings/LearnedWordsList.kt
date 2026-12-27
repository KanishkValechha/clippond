package app.clippond.keyboard.settings

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.Quiet

/** There may be thousands, so only those on the screen are drawn. */
@Composable
fun LearnedWordsList(act: PageActions) {
    var words by remember { mutableStateOf<List<String>?>(null) }
    LaunchedEffect(Unit) { words = act.learnedWords() }
    val known = words ?: return
    if (known.isEmpty()) {
        Quiet(stringResource(R.string.set_no_learned_words))
        return
    }
    LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(bottom = 24.dp)) {
        itemsIndexed(known, key = { _, word -> word }) { i, word ->
            if (i > 0) HorizontalDivider()
            RemovableRow(word, null) {
                act.forget(word)
                words = known - word
            }
        }
    }
}
