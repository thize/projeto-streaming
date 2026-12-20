package local.stream

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

@Composable
private fun Option(title:String, initial:Boolean, update:(Boolean)->Boolean) {
    var checked by remember(initial) { mutableStateOf(initial) }
    Row(
        Modifier.fillMaxWidth().heightIn(min=56.dp)
            .toggleable(checked, role=Role.Switch) { checked=update(it) }
            .padding(horizontal=16.dp,vertical=6.dp),
        verticalAlignment=Alignment.CenterVertically
    ) {
        Text(title, Modifier.weight(1f).padding(end=12.dp))
        Switch(checked, onCheckedChange=null)
    }
}

@Composable
internal fun SessionOptions(
    sound:Boolean, direct:Boolean, camera:Boolean, library:Boolean, text:Boolean, mic:Boolean,
    lowLatency:Boolean, economy:Boolean, onEconomy:(Boolean)->Unit, onLowLatency:(Boolean)->Unit,
    onSound:(Boolean)->Unit, onDirect:(Boolean)->Unit, onCamera:(Boolean)->Boolean,
    onLibrary:(Boolean)->Unit, onText:(Boolean)->Unit, onMic:(Boolean)->Boolean
) {
    MaterialTheme(colorScheme=lightColorScheme(primary=Color(0xff1559c0))) {
        Column(Modifier.fillMaxWidth().padding(vertical=12.dp)) {
            Surface(shape=RoundedCornerShape(16.dp),color=Color.White) {
                Column {
                    Option("Ouvir o computador", sound) { onSound(it); it }
                    HorizontalDivider()
                    if (android.os.Build.VERSION.SDK_INT >= 30) {
                        Option("Baixa latência em aparelhos compatíveis", lowLatency) { onLowLatency(it); it }
                        HorizontalDivider()
                    }
                    Option("Economizar bateria · até 30 fps", economy) { onEconomy(it); it }
                    HorizontalDivider()
                    Option("Toque direto em vez de touchpad", direct) { onDirect(it); it }
                }
            }
            Text("Próxima sessão",style=MaterialTheme.typography.titleMedium,
                modifier=Modifier.padding(top=20.dp,bottom=8.dp))
            Surface(shape=RoundedCornerShape(16.dp),color=Color.White) {
                Column {
                    Option("Biblioteca de aplicativos", library) { onLibrary(it); it }
                    HorizontalDivider()
                    Option("Trocar texto", text) { onText(it); it }
                    HorizontalDivider()
                    Option("Prévia da câmera frontal", camera, onCamera)
                    HorizontalDivider()
                    Option("Microfone", mic, onMic)
                }
            }
        }
    }
}
