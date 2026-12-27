package app.clippond.keyboard.settings

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.SmallButton
import app.clippond.ui.about
import kotlinx.coroutines.launch

@Composable
fun PhotoSetting(now: KeyboardSettings, act: PageActions) {
    val scope = rememberCoroutineScope()
    var failed by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(PickVisualMedia()) { photo ->
        if (photo != null) scope.launch { failed = !act.takePhoto(photo) }
    }
    Column(Modifier.fillMaxWidth().padding(16.dp)) {
        FlowRow(
            Modifier.fillMaxWidth(),
            Arrangement.SpaceBetween,
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.set_photo))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (now.photo) {
                    val remove = stringResource(R.string.remove)
                    SmallButton(remove, Modifier.about(remove, R.string.set_photo), act.removePhoto)
                }
                val choose = stringResource(if (now.photo) R.string.set_photo_change else R.string.set_photo_choose)
                SmallButton(choose, Modifier.about(choose, R.string.set_photo)) {
                    pick.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
                }
            }
        }
        if (failed) {
            Text(
                stringResource(R.string.set_photo_failed),
                Modifier.padding(top = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.error,
            )
        }
    }
}
