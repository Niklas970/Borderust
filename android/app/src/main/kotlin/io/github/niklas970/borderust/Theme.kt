package io.github.niklas970.borderust

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The same colours as in the windows on the computers. */
data class Colors(
    val background: Color,
    val card: Color,
    val well: Color,
    val border: Color,
    val text: Color,
    val muted: Color,
    val accent: Color,
    val onAccent: Color,
    val signal: Color,
    val danger: Color,
)

private val Dark = Colors(
    background = Color.Black,
    card = Color(0xFF101112),
    well = Color(0xFF18191B),
    border = Color(0xFF3A3D42),
    text = Color(0xFFE8EAEC),
    muted = Color(0xFF9AA0A8),
    accent = Color(0xFFFF8A1F),
    onAccent = Color.Black,
    signal = Color(0xFF5CCF6A),
    danger = Color(0xFFFF6B5E),
)

private val Light = Colors(
    background = Color(0xFFE9EBEE),
    card = Color(0xFFF7F8FA),
    well = Color.White,
    border = Color(0xFFA9B0BA),
    text = Color(0xFF101215),
    muted = Color(0xFF4E5660),
    accent = Color(0xFFC25E00),
    onAccent = Color.White,
    signal = Color(0xFF2F8A3C),
    danger = Color(0xFFB83232),
)

private val LocalColors = staticCompositionLocalOf { Dark }

val colors @Composable get() = LocalColors.current

@Composable
fun BorderustTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val colors = if (dark) Dark else Light
    val base = if (dark) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = colors.accent,
        onPrimary = colors.onAccent,
        secondaryContainer = colors.well,
        background = colors.background,
        onBackground = colors.text,
        surface = colors.card,
        onSurface = colors.text,
        onSurfaceVariant = colors.muted,
        surfaceContainerHigh = colors.card,
        surfaceContainerHighest = colors.well,
        outline = colors.border,
        outlineVariant = colors.border,
        error = colors.danger,
    )
    CompositionLocalProvider(LocalColors provides colors) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}

private val Round = RoundedCornerShape(10.dp)

@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = Round,
        color = colors.card,
        border = BorderStroke(1.dp, colors.border),
    ) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp), content = content)
    }
}

/** What to do most likely. */
@Composable
fun MainButton(name: String, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    Button(
        onClick = onClick,
        modifier = modifier.fillMaxWidth().heightIn(min = 52.dp),
        enabled = enabled,
        shape = Round,
        colors = ButtonDefaults.buttonColors(
            disabledContainerColor = colors.well,
            disabledContentColor = colors.muted,
        ),
    ) {
        Text(name, fontSize = 16.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
    }
}

/** Everything else. */
@Composable
fun SideButton(
    name: String,
    modifier: Modifier = Modifier,
    color: Color = colors.text,
    on: Boolean = false,
    onClick: () -> Unit,
) {
    Button(
        onClick = onClick,
        modifier = modifier.heightIn(min = 48.dp),
        shape = Round,
        colors = ButtonDefaults.buttonColors(
            containerColor = if (on) colors.accent else colors.well,
            contentColor = if (on) colors.onAccent else color,
        ),
        border = BorderStroke(1.dp, if (on) colors.accent else colors.border),
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Text(name, fontSize = 14.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
    }
}

@Composable
fun Hint(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, color = colors.muted, fontSize = 14.sp, lineHeight = 20.sp)
}

@Composable
fun Title(text: String, hint: String) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(text, fontSize = 26.sp, lineHeight = 32.sp, fontWeight = FontWeight.Bold)
        Hint(hint)
    }
}
