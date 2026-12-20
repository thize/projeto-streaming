package local.stream

import android.content.SharedPreferences
import androidx.core.content.edit

internal class Profiles(private val store: SharedPreferences) {
    val favorite get() = store.getString("favorite",null)
    private fun option(key: String) = if (store.contains(key)) store.getBoolean(key,false) else null
    operator fun get(ip: String) = ComputerProfile(ip,store.getString("name/$ip","").orEmpty(),
        option("sound/$ip"),option("direct/$ip")).normalized()

    fun save(value: ComputerProfile, pin: Boolean) {
        val p = value.normalized()
        store.edit {
            if (pin) putString("favorite",p.ip)
            else if (favorite == p.ip) remove("favorite")
            putString("name/${p.ip}",p.name.ifEmpty { null })
            if (p.sound == null) remove("sound/${p.ip}") else putBoolean("sound/${p.ip}",p.sound)
            if (p.direct == null) remove("direct/${p.ip}") else putBoolean("direct/${p.ip}",p.direct)
        }
    }
}
