package app.clippond.pairing

import android.content.Context
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.viewfinder.core.ImplementationMode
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
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.withResumed
import app.clippond.R
import app.clippond.ui.Quiet
import java.util.concurrent.Executors
import kotlinx.coroutines.awaitCancellation
import zxingcpp.BarcodeReader

/** Shows the camera and reports the first pairing code it sees, once each time its page is opened or returned to. */
@Composable
fun Scanner(modifier: Modifier, onCode: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val found by rememberUpdatedState(onCode)
    var surface by remember { mutableStateOf<SurfaceRequest?>(null) }
    var failed by remember { mutableStateOf(false) }
    var reported by remember { mutableStateOf(false) }
    // Turning back while the page still slides away returns to this same scanner, and not to a new one.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { reported = false }

    LaunchedEffect(owner) {
        try {
            scan(context, owner, onSurface = { surface = it }) {
                if (!reported) {
                    reported = true
                    found(it)
                }
            }
        } catch (_: IllegalArgumentException) {
            failed = true // There is no camera on the back.
        } catch (_: IllegalStateException) {
            failed = true
        }
    }
    val label = stringResource(R.string.camera)
    Box(modifier.semantics { contentDescription = label }.background(MaterialTheme.colorScheme.surfaceContainer), Alignment.Center) {
        // Otherwise it is a window of its own behind ours, which is black at first and lags behind a page that slides.
        surface?.let { CameraXViewfinder(it, Modifier.fillMaxSize(), ImplementationMode.EMBEDDED) }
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
    val worker = Executors.newSingleThreadExecutor()
    val preview = Preview.Builder().build().apply { setSurfaceProvider(onSurface) }
    val analysis = ImageAnalysis.Builder().build()
    analysis.setAnalyzer(worker) { image ->
        val link = image.use(reader::read).firstNotNullOfOrNull { it.text?.takeIf(::isPairingLink) }
        if (link != null) context.mainExecutor.execute { onCode(link) }
    }
    try {
        // Starting the camera takes long enough to be seen, so the page slides in first.
        owner.lifecycle.withResumed {
            provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
        }
        awaitCancellation()
    } finally {
        provider.unbind(preview, analysis)
        analysis.clearAnalyzer()
        worker.shutdown()
    }
}
