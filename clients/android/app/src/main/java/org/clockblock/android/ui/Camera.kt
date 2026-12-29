// The camera on pause and block screens (ADR 0048): yourself while you wait,
// or a code to scan. Only ever a live picture: nothing is recorded, stored
// or sent, and it closes with the screen.

package org.clockblock.android.ui

import android.Manifest
import android.content.Context
import android.content.SharedPreferences
import android.content.pm.PackageManager
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.view.CameraController
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.util.concurrent.Executors
import org.clockblock.android.Codes

object Camera {
    /** Whether to show the user while they wait, and on block screens. */
    const val WHILE_WAITING = "while_waiting"
    const val WHEN_BLOCKED = "when_blocked"

    fun prefs(context: Context): SharedPreferences = context.getSharedPreferences("camera", Context.MODE_PRIVATE)

    fun allowed(context: Context) =
        ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    fun here(context: Context) = context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
}

/** The front camera, like a mirror. `failed` when there is none or a call uses it. */
@Composable
fun Mirror(modifier: Modifier = Modifier, failed: () -> Unit) {
    LivePicture(CameraSelector.DEFAULT_FRONT_CAMERA, modifier, failed)
}

/** The back camera, until it has read a code: twice the same, since barcodes are misread at times. */
@Composable
fun Scanner(modifier: Modifier = Modifier, failed: () -> Unit, onCode: (String) -> Unit) {
    val found by rememberUpdatedState(onCode)
    val context = LocalContext.current
    val reader = remember {
        var last: String? = null
        val main = ContextCompat.getMainExecutor(context)
        return@remember { image: ImageProxy ->
            image.use {
                val code = Codes.read(it.light(), it.width, it.height, it.imageInfo.rotationDegrees)
                if (code != null && code == last) main.execute { found(code) }
                if (code != null) last = code
            }
        }
    }
    LivePicture(CameraSelector.DEFAULT_BACK_CAMERA, modifier, failed, reader)
}

/** How light each pixel is, without the padding at the end of a row. */
private fun ImageProxy.light(): ByteArray {
    val plane = planes[0]
    val out = ByteArray(width * height)
    for (y in 0 until height) {
        plane.buffer.position(y * plane.rowStride)
        plane.buffer.get(out, y * width, width)
    }
    return out
}

@Composable
private fun LivePicture(
    which: CameraSelector,
    modifier: Modifier,
    failed: () -> Unit,
    read: ((ImageProxy) -> Unit)? = null,
) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val fail by rememberUpdatedState(failed)
    val controller = remember(which) { LifecycleCameraController(context) }
    DisposableEffect(controller, owner) {
        val worker = Executors.newSingleThreadExecutor()
        controller.setEnabledUseCases(if (read != null) CameraController.IMAGE_ANALYSIS else 0)
        if (read != null) {
            controller.imageAnalysisBackpressureStrategy = ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST
            controller.setImageAnalysisAnalyzer(worker, read)
        }
        controller.initializationFuture.addListener({
            try {
                if (!controller.hasCamera(which)) return@addListener fail()
                controller.cameraSelector = which
                controller.bindToLifecycle(owner)
                controller.cameraInfo?.cameraState?.observe(owner) { s: CameraState -> if (s.error != null) fail() }
            } catch (_: Exception) {
                fail()
            }
        }, ContextCompat.getMainExecutor(context))
        onDispose {
            controller.unbind()
            worker.shutdown()
        }
    }
    AndroidView(
        { PreviewView(it).apply { scaleType = PreviewView.ScaleType.FILL_CENTER } },
        modifier,
        update = { it.controller = controller },
    )
}
