package dev.creso.edit.ios

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.UIKitInteropInteractionMode
import androidx.compose.ui.viewinterop.UIKitInteropProperties
import androidx.compose.ui.viewinterop.UIKitView
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.QrScanner
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import platform.AVFoundation.AVAuthorizationStatusAuthorized
import platform.AVFoundation.AVAuthorizationStatusNotDetermined
import platform.AVFoundation.AVCaptureConnection
import platform.AVFoundation.AVCaptureDevice
import platform.AVFoundation.AVCaptureDeviceInput
import platform.AVFoundation.AVCaptureMetadataOutput
import platform.AVFoundation.AVCaptureMetadataOutputObjectsDelegateProtocol
import platform.AVFoundation.AVCaptureOutput
import platform.AVFoundation.AVCaptureSession
import platform.AVFoundation.AVCaptureVideoOrientationLandscapeLeft
import platform.AVFoundation.AVCaptureVideoOrientationLandscapeRight
import platform.AVFoundation.AVCaptureVideoOrientationPortrait
import platform.AVFoundation.AVCaptureVideoOrientationPortraitUpsideDown
import platform.AVFoundation.AVCaptureVideoPreviewLayer
import platform.AVFoundation.AVLayerVideoGravityResizeAspectFill
import platform.AVFoundation.AVMediaTypeVideo
import platform.AVFoundation.AVMetadataMachineReadableCodeObject
import platform.AVFoundation.AVMetadataObjectTypeQRCode
import platform.AVFoundation.authorizationStatusForMediaType
import platform.AVFoundation.requestAccessForMediaType
import platform.CoreGraphics.CGRectMake
import platform.QuartzCore.CATransaction
import platform.UIKit.UIColor
import platform.UIKit.UIInterfaceOrientationLandscapeLeft
import platform.UIKit.UIInterfaceOrientationLandscapeRight
import platform.UIKit.UIInterfaceOrientationPortraitUpsideDown
import platform.UIKit.UIView
import platform.darwin.NSObject
import platform.darwin.dispatch_get_main_queue
import kotlin.coroutines.resume

/** Asks for the camera if the user was not asked yet; returns whether the app may use it. */
internal suspend fun requestCamera(): Boolean = when (AVCaptureDevice.authorizationStatusForMediaType(AVMediaTypeVideo)) {
    AVAuthorizationStatusAuthorized -> true
    AVAuthorizationStatusNotDetermined -> suspendCancellableCoroutine { waiting ->
        AVCaptureDevice.requestAccessForMediaType(AVMediaTypeVideo) { waiting.resume(it) }
    }
    else -> false
}

private const val TURN_CHECK_MS = 300L

/** Some iPads turn the camera off while another app is on the screen as well. */
private const val BLOCKED = "The camera is not available right now. Make CresoEdit fill the screen, or type the code instead."

/** Reads QR codes on the phone itself; no picture leaves it. */
class CameraQrScanner : QrScanner {
    @OptIn(ExperimentalForeignApi::class)
    @Composable
    override fun View(modifier: Modifier, onCode: (String) -> Unit, onUnavailable: (String?) -> Unit) {
        val currentOnCode by rememberUpdatedState(onCode)
        val currentOnUnavailable by rememberUpdatedState(onUnavailable)
        val session = remember { AVCaptureSession() }
        val reader = remember { QrReader { currentOnCode(it) } }
        val view = remember { CameraView(session) }
        val isTablet = remember { currentDevice() == DeviceKind.IPad }
        LaunchedEffect(session) {
            if (!requestCamera()) {
                currentOnUnavailable("Allow the camera for CresoEdit in the system settings, or type the code instead.")
                return@LaunchedEffect
            }
            if (!session.connect(reader)) {
                currentOnUnavailable("The camera cannot be used. Type the code instead.")
                return@LaunchedEffect
            }
            try {
                // Starting and stopping block until the camera did it.
                withContext(Dispatchers.IO) { session.startRunning() }
                var isBlocked = false
                // Turning the phone from one side to the other changes no size and causes no layout.
                while (true) {
                    view.turnPicture()
                    if (isTablet && session.isInterrupted() != isBlocked) {
                        isBlocked = !isBlocked
                        currentOnUnavailable(if (isBlocked) BLOCKED else null)
                    }
                    delay(TURN_CHECK_MS)
                }
            } finally {
                withContext(NonCancellable + Dispatchers.IO) { session.stopRunning() }
            }
        }
        UIKitView(
            factory = { view },
            modifier = modifier,
            properties = UIKitInteropProperties(interactionMode = null as UIKitInteropInteractionMode?),
        )
    }

    /** Leads the back camera into [reader]; `false` when there is no camera. */
    @OptIn(ExperimentalForeignApi::class)
    private fun AVCaptureSession.connect(reader: QrReader): Boolean {
        val camera = AVCaptureDevice.defaultDeviceWithMediaType(AVMediaTypeVideo) ?: return false
        val input = AVCaptureDeviceInput.deviceInputWithDevice(camera, null) ?: return false
        val output = AVCaptureMetadataOutput()
        if (isMultitaskingCameraAccessSupported()) setMultitaskingCameraAccessEnabled(true)
        if (!canAddInput(input) || !canAddOutput(output)) return false
        addInput(input)
        addOutput(output)
        output.setMetadataObjectsDelegate(reader, dispatch_get_main_queue())
        // Only types of the connected camera are allowed here; another one would crash the app.
        if (AVMetadataObjectTypeQRCode !in output.availableMetadataObjectTypes) return false
        output.metadataObjectTypes = listOf(AVMetadataObjectTypeQRCode)
        return true
    }
}

private class QrReader(private val onCode: (String) -> Unit) : NSObject(), AVCaptureMetadataOutputObjectsDelegateProtocol {
    private var last: String? = null

    override fun captureOutput(
        output: AVCaptureOutput,
        didOutputMetadataObjects: List<*>,
        fromConnection: AVCaptureConnection,
    ) {
        val code = didOutputMetadataObjects.firstNotNullOfOrNull { (it as? AVMetadataMachineReadableCodeObject)?.stringValue }
        if (code == null || code == last) return
        last = code
        onCode(code)
    }
}

/** The camera picture, turned the way the app is. */
@OptIn(ExperimentalForeignApi::class)
private class CameraView(session: AVCaptureSession) : UIView(CGRectMake(0.0, 0.0, 0.0, 0.0)) {
    private val picture = AVCaptureVideoPreviewLayer(session = session).apply { videoGravity = AVLayerVideoGravityResizeAspectFill }

    init {
        backgroundColor = UIColor.blackColor
        layer.addSublayer(picture)
    }

    override fun layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        picture.frame = bounds
        CATransaction.commit()
        turnPicture()
    }

    /** Does nothing before the session has a camera. */
    fun turnPicture() {
        val connection = picture.connection ?: return
        if (!connection.supportsVideoOrientation) return
        val orientation = when (window?.windowScene?.interfaceOrientation) {
            UIInterfaceOrientationLandscapeLeft -> AVCaptureVideoOrientationLandscapeLeft
            UIInterfaceOrientationLandscapeRight -> AVCaptureVideoOrientationLandscapeRight
            UIInterfaceOrientationPortraitUpsideDown -> AVCaptureVideoOrientationPortraitUpsideDown
            else -> AVCaptureVideoOrientationPortrait
        }
        if (connection.videoOrientation != orientation) connection.videoOrientation = orientation
    }
}
