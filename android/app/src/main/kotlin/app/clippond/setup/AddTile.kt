package app.clippond.setup

import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Context
import android.graphics.drawable.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.clippond.R
import app.clippond.send.SendTile
import app.clippond.ui.Quiet
import app.clippond.ui.SecondButton

/** Android asks the user once, and then says whether the tile is there. */
@Composable
fun AddTile() {
    val context = LocalContext.current
    var added by rememberSaveable { mutableStateOf(false) }
    if (added) {
        Quiet(stringResource(R.string.tile_added))
    } else {
        SecondButton(stringResource(R.string.add_tile)) { askForTile(context) { added = true } }
    }
}

private fun askForTile(context: Context, onAdded: () -> Unit) {
    context.getSystemService(StatusBarManager::class.java).requestAddTileService(
        ComponentName(context, SendTile::class.java),
        context.getString(R.string.send_clipboard),
        Icon.createWithResource(context, R.drawable.ic_clippond),
        context.mainExecutor,
    ) { result ->
        val there = result == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED ||
            result == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED
        if (there) onAdded()
    }
}
