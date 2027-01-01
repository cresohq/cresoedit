package dev.creso.edit.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.InlineImage
import dev.creso.edit.platform.Images
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.io.encoding.Base64

/** A picture that is still loading, loaded, or unreadable. */
private sealed interface Picture {
    data object Loading : Picture
    data object Broken : Picture
    class Ready(val bitmap: ImageBitmap) : Picture
}

@Composable
private fun rememberPicture(key: Any, maxEdge: Int, load: suspend (Images) -> ImageBitmap?): Picture {
    val images = LocalApp.current.platform.images
    val picture by produceState<Picture>(Picture.Loading, key, maxEdge) {
        value = load(images)?.let { Picture.Ready(it) } ?: Picture.Broken
    }
    return picture
}

private suspend fun decode(images: Images, image: InlineImage, maxEdge: Int): ImageBitmap? {
    val bytes = withContext(Dispatchers.Default) {
        try {
            Base64.decode(image.data)
        } catch (_: IllegalArgumentException) {
            null
        }
    }
    return bytes?.let { images.decode(it, maxEdge) }
}

@Composable
private fun PictureView(picture: Picture, label: String, modifier: Modifier, scale: ContentScale, framed: Boolean = false) {
    Box(modifier, Alignment.Center) {
        when (picture) {
            Picture.Loading -> CircularProgressIndicator(Modifier.size(24.dp), Creso.colors.accent)
            Picture.Broken -> Muted("Image cannot be shown")
            is Picture.Ready -> Image(picture.bitmap, label, if (framed) frame(picture.bitmap) else Modifier.fillMaxSize(), contentScale = scale)
        }
    }
}

/** Shows where a picture ends: a screenshot of this app would otherwise look like the app itself. */
@Composable
private fun frame(bitmap: ImageBitmap) =
    Modifier.aspectRatio(bitmap.width.toFloat() / bitmap.height).clip(ThumbnailShape).border(1.dp, Color.White.copy(alpha = 0.4f), ThumbnailShape)

private const val THUMBNAIL_EDGE = 360
private const val FULL_EDGE = 2048
private val ThumbnailShape = RoundedCornerShape(10.dp)

/** An image of a message; a tap opens it on the full screen. */
@Composable
fun Thumbnail(image: InlineImage, all: List<InlineImage>, index: Int) {
    val navigator = LocalNavigator.current
    val picture = rememberPicture(image, THUMBNAIL_EDGE) { decode(it, image, THUMBNAIL_EDGE) }
    PictureView(
        picture, "Image ${index + 1}",
        Modifier.size(120.dp).clip(ThumbnailShape).background(Creso.colors.elevated)
            .clickable(onClickLabel = "Show full screen", role = Role.Button) { navigator.gallery = ImageGallery(all, index) },
        ContentScale.Crop,
    )
}

@Composable
fun BytesThumbnail(bytes: ByteArray, label: String, modifier: Modifier) {
    val picture = rememberPicture(bytes, THUMBNAIL_EDGE) { it.decode(bytes, THUMBNAIL_EDGE) }
    PictureView(picture, label, modifier.clip(ThumbnailShape).background(Creso.colors.elevated), ContentScale.Crop)
}

/** Images on the full screen: swipe between them, pinch or double tap to zoom. */
@Composable
fun GalleryView(gallery: ImageGallery, onClose: () -> Unit) {
    BackHandler(onBack = onClose)
    val pager = rememberPagerState(gallery.index) { gallery.images.size }
    var zoomed by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        HorizontalPager(pager, Modifier.fillMaxSize(), userScrollEnabled = !zoomed) { page ->
            ZoomableImage(gallery.images[page], page, isShown = pager.currentPage == page) { zoomed = it }
        }
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(8.dp)) {
            if (gallery.images.size > 1) {
                Text("${pager.currentPage + 1} / ${gallery.images.size}", Modifier.align(Alignment.TopCenter).padding(12.dp), Color.White)
            }
            IconAction(
                Icons.Close, "Close", onClose,
                Modifier.align(Alignment.TopEnd).background(Color.White, CircleShape), tint = Color.Black,
            )
        }
    }
}

@Composable
private fun ZoomableImage(image: InlineImage, page: Int, isShown: Boolean, onZoom: (Boolean) -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    var size by remember { mutableStateOf(IntSize.Zero) }
    val picture = rememberPicture(image, FULL_EDGE) { decode(it, image, FULL_EDGE) }

    /** Zooms around [around], the point between the fingers, and moves by [move]. */
    fun zoomTo(next: Float, around: Offset = Offset.Unspecified, move: Offset = Offset.Zero) {
        val target = next.coerceIn(1f, MAX_ZOOM)
        val center = Offset(size.width / 2f, size.height / 2f)
        val fixed = if (around.isSpecified) around - center else Offset.Zero
        val moved = fixed - (fixed - offset) * (target / scale) + move
        scale = target
        val limitX = size.width * (scale - 1) / 2
        val limitY = size.height * (scale - 1) / 2
        offset = Offset(moved.x.coerceIn(-limitX, limitX), moved.y.coerceIn(-limitY, limitY))
        onZoom(scale > 1f)
    }
    LaunchedEffect(isShown) { if (!isShown) zoomTo(1f) }
    val state = rememberTransformableState { centroid, zoom, pan, _ -> zoomTo(scale * zoom, centroid, pan) }
    PictureView(
        picture, "Image ${page + 1}",
        Modifier.fillMaxSize().onSizeChanged { size = it }
            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { zoomTo(if (scale > 1f) 1f else DOUBLE_TAP_ZOOM, it) }) }
            .transformable(state, canPan = { scale > 1f })
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
                translationX = offset.x
                translationY = offset.y
            }
            // Inside the zoom, so that a zoomed picture uses the full screen. The top leaves room for the close button.
            .windowInsetsPadding(WindowInsets.safeDrawing).padding(start = 16.dp, top = 64.dp, end = 16.dp, bottom = 16.dp),
        ContentScale.Fit, framed = true,
    )
}

private const val MAX_ZOOM = 6f
private const val DOUBLE_TAP_ZOOM = 2.5f
