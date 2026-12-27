package app.clippond.settings

import android.content.res.AssetManager
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.clippond.R
import app.clippond.keyboard.settings.PageRow
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.Page

/** What the app contains of others. A text is named as its file in `assets/licences`. */
@Composable
fun LicencesScreen(onOpen: (path: String) -> Unit, onBack: () -> Unit) {
    val assets = LocalContext.current.assets
    Page(stringResource(R.string.licences), onBack) {
        listOf(R.string.licences_used to USED, R.string.licences_full to FULL).forEach { (heading, folder) ->
            val names = remember(folder) { assets.list(folder).orEmpty().filter { it.endsWith(TXT) }.sorted() }
            Heading(stringResource(heading))
            Card {
                names.forEachIndexed { i, name ->
                    if (i > 0) HorizontalDivider()
                    PageRow(name.removeSuffix(TXT), null) { onOpen("$folder/$name") }
                }
            }
        }
    }
}

@Composable
fun LicenceScreen(path: String, onBack: () -> Unit) {
    val assets = LocalContext.current.assets
    val text = remember(path) { assets.read(path) }
    Page(path.substringAfterLast('/').removeSuffix(TXT), onBack) {
        SelectionContainer { Text(text) }
    }
}

private fun AssetManager.read(path: String) = open(path).bufferedReader().use { it.readText() }

private const val TXT = ".txt"
private const val USED = "licences/used"
private const val FULL = "licences/full"
