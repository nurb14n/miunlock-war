package id.miwar.login

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Palet hangat bernuansa brand Xiaomi. Primary light digelapkan agar teks putih
// di atasnya tetap lolos kontras WCAG AA (>= 4.5:1).
private val OrangeContainer = Color(0xFFFFE2CC)

private val LightColors = lightColorScheme(
    primary = Color(0xFFB54800),
    onPrimary = Color.White,
    primaryContainer = OrangeContainer,
    onPrimaryContainer = Color(0xFF3B1400),
    secondary = Color(0xFF72564A),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFF6DED3),
    onSecondaryContainer = Color(0xFF2B1912),
    tertiary = Color(0xFF2E6F35),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFD3EFD3),
    onTertiaryContainer = Color(0xFF08390F),
    error = Color(0xFFB3261E),
    onError = Color.White,
    errorContainer = Color(0xFFFFDAD6),
    onErrorContainer = Color(0xFF410002),
    background = Color(0xFFFAF7F5),
    onBackground = Color(0xFF201A17),
    surface = Color.White,
    onSurface = Color(0xFF201A17),
    surfaceVariant = Color(0xFFF2ECE8),
    onSurfaceVariant = Color(0xFF625A55),
    outline = Color(0xFF8B817B),
    outlineVariant = Color(0xFFDDD5D0),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFFCF9F7),
    surfaceContainer = Color(0xFFF6F2F0),
    surfaceContainerHigh = Color(0xFFF0ECE9),
    surfaceContainerHighest = Color(0xFFEAE5E2),
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFFFFB68A),
    onPrimary = Color(0xFF5C2000),
    primaryContainer = Color(0xFF7D3100),
    onPrimaryContainer = Color(0xFFFFDBC6),
    secondary = Color(0xFFE1C0B4),
    onSecondary = Color(0xFF412A21),
    secondaryContainer = Color(0xFF5A4137),
    onSecondaryContainer = Color(0xFFFFDCD0),
    tertiary = Color(0xFF9DD59D),
    onTertiary = Color(0xFF00390E),
    tertiaryContainer = Color(0xFF1C521F),
    onTertiaryContainer = Color(0xFFD3EFD3),
    error = Color(0xFFFFB4AB),
    onError = Color(0xFF690005),
    errorContainer = Color(0xFF93000A),
    onErrorContainer = Color(0xFFFFDAD6),
    background = Color(0xFF141210),
    onBackground = Color(0xFFEDE0DA),
    surface = Color(0xFF1C1917),
    onSurface = Color(0xFFEDE0DA),
    surfaceVariant = Color(0xFF2E2926),
    onSurfaceVariant = Color(0xFFD2C3BC),
    outline = Color(0xFF9C8E87),
    outlineVariant = Color(0xFF4C4541),
    surfaceContainerLowest = Color(0xFF0F0D0C),
    surfaceContainerLow = Color(0xFF191614),
    surfaceContainer = Color(0xFF1D1A18),
    surfaceContainerHigh = Color(0xFF272320),
    surfaceContainerHighest = Color(0xFF322D2A),
)

private val AppTypography = Typography(
    headlineLarge = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 30.sp, lineHeight = 38.sp),
    headlineMedium = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 26.sp, lineHeight = 34.sp),
    headlineSmall = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 24.sp, lineHeight = 32.sp),
    titleLarge = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 21.sp, lineHeight = 27.sp),
    titleMedium = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 16.sp, lineHeight = 23.sp),
    titleSmall = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 14.sp, lineHeight = 20.sp),
    bodyLarge = TextStyle(fontSize = 16.sp, lineHeight = 24.sp),
    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 21.sp),
    bodySmall = TextStyle(fontSize = 12.5.sp, lineHeight = 17.sp),
    labelLarge = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 14.sp, lineHeight = 19.sp),
    labelMedium = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 12.5.sp, lineHeight = 16.sp),
    labelSmall = TextStyle(fontSize = 11.sp, lineHeight = 15.sp),
)

@Composable
fun MiwarTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        typography = AppTypography,
        colorScheme = if (isSystemInDarkTheme()) DarkColors else LightColors,
        shapes = Shapes(
            extraSmall = RoundedCornerShape(10.dp),
            small = RoundedCornerShape(12.dp),
            medium = RoundedCornerShape(16.dp),
            large = RoundedCornerShape(20.dp),
            extraLarge = RoundedCornerShape(28.dp),
        ),
        content = content,
    )
}
