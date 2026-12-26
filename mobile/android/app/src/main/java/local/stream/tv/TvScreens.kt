package local.stream.tv

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

internal enum class TvScreen { HOME, ADD, PREFERENCES, FORGET, SESSION }

internal data class Computer(val ip: String, val title: String, val state: String)

internal data class Setting(val title: String, val value: String, val change: () -> Unit)

@Composable
private fun Page(content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(SafeArea), content = content)

@Composable
internal fun HomeScreen(
    saved: List<Computer>, found: List<String>, resume: Computer?, message: String, searching: Boolean,
    connect: (String, Boolean, Boolean) -> Unit, forget: (String) -> Unit,
    add: () -> Unit, preferences: () -> Unit, search: () -> Unit, exit: () -> Unit
) = Page {
    Title("Stream")
    Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(32.dp)) {
        val first = initialFocus()
        Column(Modifier.width(300.dp).verticalScroll(rememberScrollState()).padding(4.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            val wide = Modifier.fillMaxWidth()
            if (resume != null) TvButton("Retomar", wide, resume.title, first) { connect(resume.ip, true, true) }
            TvButton("Adicionar computador", wide, focus = first.takeIf { resume == null && saved.isEmpty() }) { add() }
            TvButton("Buscar na rede", wide) { search() }
            TvButton("Preferências", wide) { preferences() }
            TvButton("Sair", wide) { exit() }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(4.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (message.isNotEmpty()) Body(message)
            if (saved.isNotEmpty()) {
                Text("Meus computadores", fontSize = 22.sp, fontWeight = FontWeight.Bold)
                for (computer in saved) key(computer.ip) {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TvButton(computer.title, Modifier.weight(1f), computer.state,
                            first.takeIf { resume == null && computer == saved.first() }) { connect(computer.ip, true, false) }
                        TvButton("Esquecer") { forget(computer.ip) }
                    }
                }
            }
            if (found.isNotEmpty()) {
                Text("Encontrados na rede", fontSize = 22.sp, fontWeight = FontWeight.Bold)
                for (ip in found) key(ip) {
                    TvButton(ip, Modifier.fillMaxWidth(), "Pedir acesso") { connect(ip, false, false) }
                }
            }
            when {
                searching -> Body("Buscando na rede local…")
                saved.isEmpty() && found.isEmpty() -> Body(
                    "Nenhum computador encontrado. Ative o compartilhamento no computador, na mesma rede, " +
                        "ou use Adicionar computador.")
            }
        }
    }
}

@Composable
internal fun AddScreen(
    address: String, qr: Bitmap?, url: String, note: String,
    type: () -> Unit, connect: () -> Unit, renew: () -> Unit, back: () -> Unit
) = Page {
    Title("Adicionar computador")
    Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(32.dp)) {
        val typing = initialFocus()
        val connecting = remember { androidx.compose.ui.focus.FocusRequester() }
        // An address that arrived from the phone is one OK away from connecting.
        LaunchedEffect(address) {
            if (address.isNotEmpty()) {
                withFrameNanos { }
                runCatching { connecting.requestFocus() }
            }
        }
        Column(Modifier.weight(1f).padding(4.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Body("Informe o endereço IP do computador. Depois, a TV mostra um código de 6 dígitos para você confirmar nele.")
            val wide = Modifier.fillMaxWidth()
            TvButton("Digitar endereço", wide, address.ifEmpty { "Exemplo: 192.168.1.10" }, typing) { type() }
            if (address.isNotEmpty()) TvButton("Conectar", wide, address, connecting) { connect() }
            TvButton("Voltar", wide) { back() }
        }
        Card(Modifier.width(360.dp)) {
            if (qr != null) {
                Body("Ou leia com o celular para digitar lá")
                Spacer(Modifier.height(10.dp))
                Image(qr.asImageBitmap(), "QR code para digitar o endereço pelo celular", Modifier.size(210.dp))
                Spacer(Modifier.height(8.dp))
                Text(url, fontSize = 14.sp, fontFamily = FontFamily.Monospace)
                Body(note)
            } else {
                Body(note)
                Spacer(Modifier.height(12.dp))
                TvButton("Gerar novo código") { renew() }
            }
        }
    }
}

@Composable
internal fun SettingsScreen(settings: List<Setting>, note: String, back: () -> Unit) = Page {
    Title("Preferências")
    val first = initialFocus()
    Column(Modifier.width(620.dp).verticalScroll(rememberScrollState()).padding(4.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val wide = Modifier.fillMaxWidth()
        settings.forEachIndexed { index, setting ->
            TvButton("${setting.title}: ${setting.value}", wide, focus = first.takeIf { index == 0 }) { setting.change() }
        }
        TvButton("Voltar", wide) { back() }
        Body(note)
    }
}

@Composable
internal fun ForgetScreen(name: String, confirm: () -> Unit, back: () -> Unit) = Page {
    Title("Esquecer computador?")
    Body("O vínculo e o perfil de $name serão apagados deste aparelho.")
    Spacer(Modifier.height(24.dp))
    val first = initialFocus()
    Row(Modifier.padding(4.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        TvButton("Cancelar", focus = first) { back() }
        TvButton("Esquecer") { confirm() }
    }
}

@Composable
internal fun ConnectingOverlay(address: String, status: String, code: String, cancel: () -> Unit) = Page {
    Column(Modifier.fillMaxSize(), Arrangement.Center, Alignment.CenterHorizontally) {
        if (code.isEmpty()) {
            Title("Conectando a $address…")
            Body(status)
        } else {
            Title("Confirme no computador")
            Body("Confira se o computador mostra este mesmo código e autorize lá.")
            Text(code, fontSize = 96.sp, fontWeight = FontWeight.Bold, letterSpacing = 12.sp,
                fontFamily = FontFamily.Monospace, modifier = Modifier.padding(vertical = 16.dp))
        }
        Spacer(Modifier.height(24.dp))
        val first = initialFocus()
        TvButton("Cancelar", focus = first) { cancel() }
    }
}

/** Text drawn over the video keeps its own dark backing, whatever the theme. */
@Composable
internal fun VideoNotes(info: String, notice: String) {
    Box(Modifier.fillMaxSize().padding(SafeArea)) {
        if (info.isNotEmpty()) Text(info, color = Color.White, fontSize = 14.sp, fontFamily = FontFamily.Monospace,
            modifier = Modifier.align(Alignment.TopStart).background(Color(0xdd0b0f17)).padding(12.dp))
        if (notice.isNotEmpty()) Text(notice, color = Color.White, fontSize = 18.sp,
            modifier = Modifier.align(Alignment.BottomStart).background(Color(0xdd0b0f17)).padding(12.dp))
    }
}

@Composable
internal fun SessionPanel(title: String, status: String, settings: List<Setting>) {
    Box(Modifier.fillMaxSize(), Alignment.CenterEnd) {
        Column(
            Modifier.fillMaxHeight().width(400.dp).background(MaterialTheme.colorScheme.background)
                .padding(start = 20.dp, end = 48.dp, top = 27.dp, bottom = 27.dp)
                .verticalScroll(rememberScrollState()).padding(4.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Text(title, fontSize = 24.sp, fontWeight = FontWeight.Bold)
            if (status.isNotEmpty()) Body(status)
            val first = initialFocus(title)
            settings.forEachIndexed { index, setting ->
                TvButton(setting.title, Modifier.fillMaxWidth(), setting.value.ifEmpty { null },
                    first.takeIf { index == 0 }) { setting.change() }
            }
        }
    }
}
