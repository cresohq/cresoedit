package dev.creso.edit

import android.Manifest
import android.view.ViewGroup
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import dev.creso.edit.platform.QrScanner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import java.util.concurrent.Executors

/** Reads QR codes on the phone itself; no picture leaves it. */
class CameraQrScanner(private val requests: ActivityRequests) : QrScanner {
    @Composable
    override fun View(modifier: Modifier, onCode: (String) -> Unit, onUnavailable: (String?) -> Unit) {
        val context = LocalContext.current
        val owner = LocalLifecycleOwner.current
        val currentOnCode by rememberUpdatedState(onCode)
        val currentOnUnavailable by rememberUpdatedState(onUnavailable)
        val preview = remember {
            PreviewView(context).apply {
                layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            }
        }
        LaunchedEffect(owner) {
            if (!requests.permission(Manifest.permission.CAMERA)) {
                currentOnUnavailable("Allow the camera for CresoEdit in the system settings, or type the code instead.")
                return@LaunchedEffect
            }
            val reading = Executors.newSingleThreadExecutor()
            val analysis = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
            analysis.setAnalyzer(reading, QrReader(this) { currentOnCode(it) })
            val picture = Preview.Builder().build().apply { surfaceProvider = preview.surfaceProvider }
            var cameras: ProcessCameraProvider? = null
            try {
                cameras = ProcessCameraProvider.awaitInstance(context)
                val camera = CameraSelector.DEFAULT_BACK_CAMERA.takeIf(cameras::hasCamera) ?: CameraSelector.DEFAULT_FRONT_CAMERA
                cameras.bindToLifecycle(owner, camera, picture, analysis)
                awaitCancellation()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) {
                // No camera, one that a policy turned off, or a camera service that fails: CameraX has
                // an exception of its own for each of them.
                currentOnUnavailable("The camera cannot be used. Type the code instead.")
            } finally {
                cameras?.unbind(picture, analysis)
                reading.shutdown()
            }
        }
        AndroidView({ preview }, modifier)
    }
}

/** Looks for a QR code in every camera frame. */
private class QrReader(private val scope: CoroutineScope, private val onCode: (String) -> Unit) : ImageAnalysis.Analyzer {
    private val reader = MultiFormatReader().apply {
        setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE)))
    }
    private var last: String? = null

    override fun analyze(image: ImageProxy) {
        val text = image.use(::read) ?: return
        if (text == last) return
        last = text
        scope.launch { onCode(text) }
    }

    private fun read(image: ImageProxy): String? {
        val plane = image.planes.first()
        val bytes = ByteArray(plane.buffer.remaining()).also { plane.buffer.get(it) }
        val source = PlanarYUVLuminanceSource(
            bytes, plane.rowStride, bytes.size / plane.rowStride, 0, 0, image.width, minOf(image.height, bytes.size / plane.rowStride), false,
        )
        return try {
            reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: NotFoundException) {
            null
        } finally {
            reader.reset()
        }
    }
}
