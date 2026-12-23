package local.stream

import androidx.compose.foundation.clickable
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
private fun <T> Choice(title:String, choices:List<Pair<T,String>>, selected:T, update:(T)->Unit) {
    var open by remember { mutableStateOf(false) }
    val current = choices.firstOrNull { it.first == selected } ?: choices.first()
    Box {
        Row(
            Modifier.fillMaxWidth().heightIn(min=56.dp)
                .clickable(role=Role.DropdownList) { open=true }
                .padding(horizontal=16.dp,vertical=6.dp),
            verticalAlignment=Alignment.CenterVertically
        ) {
            Text(title, Modifier.weight(1f).padding(end=12.dp))
            Text(current.second, color=MaterialTheme.colorScheme.primary)
        }
        DropdownMenu(open, onDismissRequest={ open=false }) {
            choices.forEach { (value,label) ->
                DropdownMenuItem(text={ Text(label) }, onClick={ open=false; update(value) })
            }
        }
    }
}

@Composable
internal fun SessionOptions(
    sound:Boolean, direct:Boolean, camera:Boolean, library:Boolean, text:Boolean, mic:Boolean,
    lowLatency:Boolean, picture:Picture, screenFps:Int, onPicture:(Picture)->Unit, economy:Boolean, onEconomy:(Boolean)->Unit, onLowLatency:(Boolean)->Unit,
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
            var quality by remember(picture) { mutableStateOf(picture) }
            fun choose(next:Picture) { quality=next; onPicture(next) }
            Text("Qualidade",style=MaterialTheme.typography.titleMedium,
                modifier=Modifier.padding(top=20.dp,bottom=8.dp))
            Surface(shape=RoundedCornerShape(16.dp),color=Color.White) {
                Column {
                    Choice("Resolução", listOf(Picture.AUTOMATIC to "Automática (Full HD)",
                        Picture.COMPUTER to "Do computador", Picture.HD to "HD"), quality.resolution) {
                        choose(quality.copy(resolution=it))
                    }
                    HorizontalDivider()
                    val rates = listOfNotNull(30 to "30", 60 to "60", (120 to "120").takeIf { screenFps >= 120 })
                    Choice("Quadros por segundo", rates, if (rates.any { it.first == quality.fps }) quality.fps else 60) {
                        choose(quality.copy(fps=it))
                    }
                    HorizontalDivider()
                    Choice("Taxa de vídeo", listOf(0 to "Automática") + Picture.RATES.map { it to "$it Mbps" }, quality.mbps) {
                        choose(quality.copy(mbps=it))
                    }
                }
            }
        }
    }
}
