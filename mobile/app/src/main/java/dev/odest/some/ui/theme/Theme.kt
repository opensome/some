package dev.odest.some.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import dev.odest.some.settings.AppColor
import dev.odest.some.settings.ThemeMode

/** What the colors around here are made from, so that a theme within the app's, as over a video, has the same. */
private val LocalAppColor = staticCompositionLocalOf { AppColor.available.first() }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SomeTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    color: AppColor = LocalAppColor.current,
    content: @Composable () -> Unit
) {
    val colorScheme = when {
        color == AppColor.MONOCHROME -> if (darkTheme) MonochromeDarkColors else MonochromeLightColors

        color == AppColor.DYNAMIC && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }

        else -> if (darkTheme) SomeDarkColors else SomeLightColors
    }

    CompositionLocalProvider(LocalAppColor provides color) {
        MaterialExpressiveTheme(
            colorScheme = colorScheme,
            motionScheme = MotionScheme.expressive(),
            typography = Typography,
            content = content
        )
    }
}

/** Whether the app is dark in this mode. */
@Composable
fun ThemeMode.isDark(): Boolean = when (this) {
    ThemeMode.SYSTEM -> isSystemInDarkTheme()
    ThemeMode.LIGHT -> false
    ThemeMode.DARK -> true
}
