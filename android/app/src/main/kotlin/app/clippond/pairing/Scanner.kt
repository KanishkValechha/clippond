package app.clippond.pairing

import android.content.Context
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.clippond.R
import app.clippond.ui.Quiet
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.awaitCancellation
import zxingcpp.BarcodeReader

/** Shows the camera and reports the first pairing code it sees, once. */
@Composable
fun Scanner(modifier: Modifier, onCode: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val found by rememberUpdatedState(onCode)
    var surface by remember { mutableStateOf<SurfaceRequest?>(null) }
    var failed by remember { mutableStateOf(false) }

    LaunchedEffect(owner) {
        try {
            scan(context, owner, onSurface = { surface = it }, onCode = { found(it) })
        } catch (_: IllegalArgumentException) {
            failed = true // There is no camera on the back.
        } catch (_: IllegalStateException) {
            failed = true
        }
    }
    val label = stringResource(R.string.camera)
    Box(modifier.semantics { contentDescription = label }.background(MaterialTheme.colorScheme.surfaceContainer), Alignment.Center) {
        surface?.let { CameraXViewfinder(it, Modifier.fillMaxSize()) }
        if (failed) Quiet(stringResource(R.string.no_camera), Modifier.padding(24.dp))
    }
}

/** Never returns. The camera is let go when this is cancelled. */
private suspend fun scan(
    context: Context,
    owner: LifecycleOwner,
    onSurface: (SurfaceRequest) -> Unit,
    onCode: (String) -> Unit,
) {
    val provider = ProcessCameraProvider.awaitInstance(context)
    val reader = BarcodeReader(
        BarcodeReader.Options(formats = setOf(BarcodeReader.Format.QR_CODE), tryHarder = true)
    )
    val done = AtomicBoolean()
    val worker = Executors.newSingleThreadExecutor()
    val preview = Preview.Builder().build().apply { setSurfaceProvider(onSurface) }
    val analysis = ImageAnalysis.Builder().build()
    analysis.setAnalyzer(worker) { image ->
        val link = image.use(reader::read).firstNotNullOfOrNull { it.text?.takeIf(::isPairingLink) }
        if (link != null && done.compareAndSet(false, true)) context.mainExecutor.execute { onCode(link) }
    }
    try {
        provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
        awaitCancellation()
    } finally {
        provider.unbind(preview, analysis)
        analysis.clearAnalyzer()
        worker.shutdown()
    }
}
