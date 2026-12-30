package dev.skymitt.agent.eyes

import android.accessibilityservice.AccessibilityService
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.view.Display
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import dev.skymitt.agent.core.Box
import dev.skymitt.agent.core.Item
import dev.skymitt.agent.core.Role
import dev.skymitt.agent.core.ScreenView
import dev.skymitt.agent.safety.Secrets
import dev.skymitt.agent.safety.Words
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import java.io.ByteArrayOutputStream
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.resume

/**
 * Reads the names of what is on the screen, and takes a picture only when asked.
 * Never call it on the main thread: the stop button lives there.
 */
internal class Eyes(private val service: AccessibilityService) {
  private val numbers = Numbers()
  private val nodes = HashMap<Int, AccessibilityNodeInfo>()
  private val views = AtomicLong()
  private val camera = Executors.newSingleThreadExecutor()
  private var privateBoxes = listOf<Box>()

  /** What belongs to this number in the last look. */
  fun node(number: Int): AccessibilityNodeInfo? = nodes[number]

  fun close() = camera.shutdown()

  fun look(): ScreenView {
    val bounds = service.getSystemService(android.view.WindowManager::class.java).maximumWindowMetrics.bounds
    val windows = service.windows.filter { window ->
      window.type == AccessibilityWindowInfo.TYPE_APPLICATION ||
        (window.type == AccessibilityWindowInfo.TYPE_SYSTEM && window.isActive)
    }
    val front = windows.firstOrNull { it.isActive } ?: windows.firstOrNull()
    val roots = windows.sortedByDescending { it === front }.mapNotNull { window ->
      window.getRoot(AccessibilityNodeInfo.FLAG_PREFETCH_DESCENDANTS_HYBRID)?.let { window to it }
    }
    val app = roots.firstOrNull { it.first === front }?.second?.packageName?.toString().orEmpty()

    numbers.begin()
    nodes.clear()
    val walk = Walk(bounds)
    for ((window, root) in roots) {
      // The user alone changes our own settings.
      if (root.packageName != service.packageName) walk.read(window.id, root)
    }
    privateBoxes = walk.privateBoxes
    return ScreenView(
      id = views.incrementAndGet(),
      app = app,
      appName = appName(app),
      title = Secrets.hide(front?.title?.toString().orEmpty()),
      width = bounds.width(),
      height = bounds.height(),
      items = walk.items,
      isSystemQuestion = roots.any { (_, root) -> isSystemQuestion(root.packageName?.toString().orEmpty()) },
      isCut = walk.isCut,
    )
  }

  private fun appName(app: String): String = runCatching {
    val packages = service.packageManager
    packages.getApplicationLabel(packages.getApplicationInfo(app, 0)).toString()
  }.getOrDefault(app)

  /** The parts of Android that ask for permissions and install apps. */
  private fun isSystemQuestion(app: String) = app.endsWith(".permissioncontroller") || app.endsWith(".packageinstaller")

  /** Null if Android or the app does not allow a picture. Secrets are black in it. */
  suspend fun picture(): ByteArray? {
    val before = look().let { privateBoxes }
    val full = withTimeoutOrNull(PICTURE_LIMIT) { shot() } ?: return null
    // The screen can move while the picture is taken.
    val after = look().let { privateBoxes }
    val scale = PICTURE_SIDE.toFloat() / maxOf(full.width, full.height)
    val small = Bitmap.createBitmap((full.width * scale).toInt(), (full.height * scale).toInt(), Bitmap.Config.ARGB_8888)
    Canvas(small).apply {
      scale(scale, scale)
      drawBitmap(full, 0f, 0f, Paint(Paint.FILTER_BITMAP_FLAG))
      val black = Paint().apply { color = Color.BLACK }
      for (box in before + after) {
        drawRect(box.left.toFloat(), box.top.toFloat(), box.right.toFloat(), box.bottom.toFloat(), black)
      }
    }
    full.recycle()
    return ByteArrayOutputStream().also { small.compress(Bitmap.CompressFormat.JPEG, 75, it) }.toByteArray()
  }

  private suspend fun shot(): Bitmap? = suspendCancellableCoroutine { waiting ->
    service.takeScreenshot(Display.DEFAULT_DISPLAY, camera, object : AccessibilityService.TakeScreenshotCallback {
      override fun onSuccess(result: AccessibilityService.ScreenshotResult) {
        val picture = result.hardwareBuffer.use { buffer ->
          Bitmap.wrapHardwareBuffer(buffer, result.colorSpace)?.copy(Bitmap.Config.ARGB_8888, false)
        }
        waiting.resume(picture)
      }

      override fun onFailure(errorCode: Int) = waiting.resume(null)
    })
  }

  /** A text that belongs to no button or field yet. */
  private class Loose(val order: Int, val text: String, val box: Box)

  private inner class Walk(private val bounds: Rect) {
    private val found = ArrayList<Pair<Int, Item>>()
    val privateBoxes = ArrayList<Box>()
    var isCut = false
      private set
    private var visited = 0

    /** From top to bottom, as in the app. */
    val items get() = found.sortedBy { it.first }.map { it.second }

    fun read(window: Int, root: AccessibilityNodeInfo) {
      for (loose in read(window, root, 0)) addText(window, loose)
    }

    /** Returns the texts inside that no button has taken as its name. */
    private fun read(window: Int, node: AccessibilityNodeInfo, depth: Int): List<Loose> {
      val order = ++visited
      if (order > MOST_NODES || depth > MOST_DEPTH) {
        isCut = true
        return emptyList()
      }
      if (!node.isVisibleToUser) return emptyList()
      val isField = node.isEditable || node.isPassword
      val inside = ArrayList<Loose>()
      if (!isField) {
        for (i in 0 until node.childCount) {
          val child = node.getChild(i, AccessibilityNodeInfo.FLAG_PREFETCH_DESCENDANTS_HYBRID) ?: continue
          inside += read(window, child, depth + 1)
        }
      }
      val rect = Rect().also(node::getBoundsInScreen)
      if (!rect.intersect(bounds) || rect.isEmpty) return inside
      val box = Box(rect.left, rect.top, rect.right, rect.bottom)

      val text = if (node.isPassword || node.isShowingHintText) "" else node.text.clean()
      val label = node.contentDescription.clean()
      if (Secrets.shows(text) || Secrets.shows(label)) privateBoxes += box
      val own = label.ifEmpty { if (isField) "" else text }
      val canTap = node.isClickable || node.isLongClickable || node.isCheckable

      if (isField) {
        val name = label.ifEmpty { fieldName(node) }
        val isSecret = node.isPassword || Words.isSecretField(name)
        if (isSecret) privateBoxes += box
        add(order, window, node, Role.FIELD, name, if (isSecret) "" else text, box, canTap = true)
        return emptyList()
      }
      if (!canTap) {
        if (node.isScrollable) add(order, window, node, Role.LIST, own, "", box, canTap = false)
        else if (own.isNotEmpty()) return inside + Loose(order, own, box)
        return inside
      }
      // A whole page can be tappable. Its texts are not the name of a button.
      val isPage = inside.size > MOST_TEXTS || rect.height() > bounds.height() * 6 / 10
      val name = own.ifEmpty { if (isPage) "" else inside.distinctBy { it.text }.joinToString(", ") { it.text } }
      val role = when {
        node.isCheckable -> Role.SWITCH
        node.className?.endsWith("ImageView") == true -> Role.IMAGE
        node.className?.contains("Button") == true -> Role.BUTTON
        else -> Role.ITEM
      }
      if (name.isNotEmpty() || !isPage) add(order, window, node, role, name, node.stateDescription.clean(), box, canTap = true)
      return if (isPage) inside else emptyList()
    }

    private fun addText(window: Int, loose: Loose) {
      val number = numbers.of("$window|text|${loose.text}")
      put(loose.order, Item(number, Role.TEXT, Secrets.hide(loose.text).take(MOST_LETTERS), box = loose.box))
    }

    private fun add(
      order: Int, window: Int, node: AccessibilityNodeInfo, role: Role, name: String, value: String, box: Box, canTap: Boolean,
    ) {
      val number = numbers.of("$window|${node.viewIdResourceName}|${node.className}|$role|$name")
      nodes[number] = node
      val item = Item(
        number = number,
        role = role,
        name = Secrets.hide(name).take(MOST_LETTERS),
        value = Secrets.hide(value).take(MOST_LETTERS),
        box = box,
        isPassword = node.isPassword,
        isEnabled = node.isEnabled,
        isFocused = node.isFocused,
        isChecked = if (node.isCheckable) node.isChecked else null,
        canTap = canTap,
        canScroll = node.isScrollable,
      )
      put(order, item)
    }

    private fun put(order: Int, item: Item) {
      if (found.size < MOST_ITEMS) found += order to item else isCut = true
    }

    private fun fieldName(node: AccessibilityNodeInfo): String =
      node.hintText.clean()
        .ifEmpty { node.labeledBy?.text.clean() }
        .ifEmpty { node.viewIdResourceName?.substringAfter(":id/")?.replace('_', ' ').orEmpty() }
  }

  /** Keeps the number of a thing as long as it stays the same. */
  private class Numbers {
    private val known = HashMap<String, Int>()
    private val seen = HashMap<String, Int>()
    private var next = 1

    fun begin() {
      seen.clear()
      if (known.size > MOST_KNOWN) known.clear()
    }

    fun of(key: String): Int {
      val nth = seen.merge(key, 1, Int::plus)
      return known.getOrPut("$key|$nth") { next++ }
    }
  }

  private companion object {
    const val MOST_NODES = 3000
    const val MOST_DEPTH = 60
    const val MOST_ITEMS = 150
    const val MOST_TEXTS = 4
    const val MOST_LETTERS = 120
    const val MOST_KNOWN = 5000
    const val PICTURE_SIDE = 1024
    const val PICTURE_LIMIT = 2_000L

    fun CharSequence?.clean() = this?.toString()?.trim()?.replace(Regex("\\s+"), " ").orEmpty()
  }
}
