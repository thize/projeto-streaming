package local.stream.tv

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** TVs crop the edges: everything stays inside a 5% margin of a 960x540 dp screen. */
internal val SafeArea = PaddingValues(horizontal = 48.dp, vertical = 27.dp)

private val Light = lightColorScheme(
    primary = Color(0xff1559c0), onPrimary = Color.White,
    background = Color(0xfff4f6fa), onBackground = Color(0xff171f31),
    surface = Color.White, onSurface = Color(0xff171f31),
    onSurfaceVariant = Color(0xff42506a), outline = Color(0xff6d778e))
private val Dark = darkColorScheme(
    primary = Color(0xff8ab4ff), onPrimary = Color(0xff0b1020),
    background = Color(0xff10131c), onBackground = Color(0xfff1f3f9),
    surface = Color(0xff1b2030), onSurface = Color(0xfff1f3f9),
    onSurfaceVariant = Color(0xffc2c9da), outline = Color(0xff8791a7))

@Composable
internal fun TvTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) Dark else Light) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, content = content)
    }
}

/** Focus is a filled block with a ring, so it reads from the sofa in both themes. */
@Composable
internal fun TvButton(
    text: String,
    modifier: Modifier = Modifier,
    detail: String? = null,
    focus: FocusRequester? = null,
    onClick: () -> Unit
) {
    var focused by remember { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(14.dp)
    val content = if (focused) colors.onPrimary else colors.onSurface
    Column(
        modifier
            .then(if (focus == null) Modifier else Modifier.focusRequester(focus))
            .onFocusChanged { focused = it.isFocused }
            .heightIn(min = 52.dp)
            .background(if (focused) colors.primary else colors.surface, shape)
            .border(if (focused) 4.dp else 1.dp, if (focused) colors.onBackground else colors.outline, shape)
            .clickable(remember { MutableInteractionSource() }, indication = null, onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.Center
    ) {
        Text(text, color = content, fontSize = 20.sp, fontWeight = FontWeight.SemiBold)
        if (detail != null) Text(detail, color = content, fontSize = 16.sp)
    }
}

/** A requester that takes the focus when its screen appears, so it is never missing. */
@Composable
internal fun initialFocus(key: Any? = Unit): FocusRequester {
    val requester = remember { FocusRequester() }
    LaunchedEffect(key) {
        // The target is attached only after the first frame.
        withFrameNanos { }
        runCatching { requester.requestFocus() }
    }
    return requester
}

@Composable
internal fun Title(text: String) = Text(text, fontSize = 34.sp, fontWeight = FontWeight.Bold,
    modifier = Modifier.padding(bottom = 16.dp))

@Composable
internal fun Body(text: String, modifier: Modifier = Modifier) =
    Text(text, fontSize = 18.sp, lineHeight = 25.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = modifier)

@Composable
internal fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(
    modifier.background(MaterialTheme.colorScheme.surface, RoundedCornerShape(18.dp))
        .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(18.dp)).padding(24.dp),
    horizontalAlignment = Alignment.CenterHorizontally
) {
    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) { content() }
}
