// Enforcement levels as the core writes them: "allow", "warn", "block", or
// {"friction": {"kind": "delay", "ms": 60000}}.

package org.clockblock.android

import kotlinx.serialization.json.JsonElement

sealed interface Level {
    data object Allow : Level
    data object Warn : Level
    data class Friction(val seconds: Int) : Level
    data object Block : Level
}

fun levelOf(j: JsonElement?): Level {
    j.str?.let {
        return when (it) {
            "warn" -> Level.Warn
            "block" -> Level.Block
            else -> Level.Allow
        }
    }
    val f = j["friction"]
    if (!f.isNull) {
        val ms = if (f["kind"].str == "delay") f["ms"].long ?: 0 else 0
        return Level.Friction((ms / 1000).toInt())
    }
    return Level.Allow
}

fun levelText(j: JsonElement?): String = when (val l = levelOf(j)) {
    Level.Allow -> "allowed"
    Level.Warn -> "warning"
    is Level.Friction -> if (l.seconds > 0) "pause ${l.seconds} s" else "pause"
    Level.Block -> "blocked"
}
