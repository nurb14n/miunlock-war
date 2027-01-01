package id.miwar.login

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Color as AndroidColor
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.MultiFormatWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel

/** QR QRIS dengan logo Mockara Gateway di tengah (sama seperti dashboard gateway). */
internal fun qrisAndroidBitmap(payload: String, size: Int = 800): Bitmap? = try {
    val hints = mapOf(
        EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.H,
        EncodeHintType.MARGIN to 4,
    )
    val matrix = MultiFormatWriter().encode(payload, BarcodeFormat.QR_CODE, size, size, hints)
    val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
    for (x in 0 until size) {
        for (y in 0 until size) {
            bitmap.setPixel(x, y, if (matrix[x, y]) AndroidColor.BLACK else AndroidColor.WHITE)
        }
    }
    drawGatewayLogo(bitmap)
    bitmap
} catch (_: Exception) {
    null
}

private fun drawGatewayLogo(bitmap: Bitmap) {
    val canvas = Canvas(bitmap)
    val size = bitmap.width.toFloat()
    val logoSize = size * 0.17f
    val pad = logoSize * 0.16f
    val boxSize = logoSize + pad * 2f
    val left = (size - logoSize) / 2f
    val top = (size - logoSize) / 2f

    fun px(v: Float) = left + v / 640f * logoSize
    fun py(v: Float) = top + v / 640f * logoSize
    fun sc(v: Float) = v / 640f * logoSize

    val padPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = AndroidColor.WHITE }
    val boxLeft = left - pad
    val boxTop = top - pad
    val boxRadius = boxSize * 0.22f
    canvas.drawRoundRect(
        RectF(boxLeft, boxTop, boxLeft + boxSize, boxTop + boxSize),
        boxRadius,
        boxRadius,
        padPaint,
    )

    val tilePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = AndroidColor.rgb(20, 115, 95) }
    canvas.drawRoundRect(
        RectF(left, top, left + logoSize, top + logoSize),
        sc(148f),
        sc(148f),
        tilePaint,
    )

    val archPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = AndroidColor.WHITE
        style = Paint.Style.FILL
    }
    val arch = Path().apply {
        moveTo(px(142f), py(520f))
        lineTo(px(142f), py(298f))
        cubicTo(px(142f), py(199f), px(218f), py(126f), px(320f), py(126f))
        cubicTo(px(422f), py(126f), px(498f), py(199f), px(498f), py(298f))
        lineTo(px(498f), py(520f))
        lineTo(px(406f), py(520f))
        lineTo(px(406f), py(304f))
        cubicTo(px(406f), py(256f), px(367f), py(218f), px(320f), py(218f))
        cubicTo(px(273f), py(218f), px(234f), py(256f), px(234f), py(304f))
        lineTo(px(234f), py(520f))
        close()
    }
    canvas.drawPath(arch, archPaint)

    val markPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = AndroidColor.rgb(143, 227, 207)
        style = Paint.Style.STROKE
        strokeWidth = sc(34f)
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    val mark = Path().apply {
        moveTo(px(270f), py(486f))
        lineTo(px(270f), py(360f))
        lineTo(px(320f), py(430f))
        lineTo(px(370f), py(360f))
        lineTo(px(370f), py(486f))
    }
    canvas.drawPath(mark, markPaint)
}
