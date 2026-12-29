// JSON values as the core sends them, with small helpers to read and edit
// them immutably (rule drafts are JSON, like on macOS).

package org.clockblock.android

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.longOrNull
import java.text.DateFormat
import java.text.Normalizer
import java.util.Date

operator fun JsonElement?.get(key: String): JsonElement = (this as? JsonObject)?.get(key) ?: JsonNull
operator fun JsonElement?.get(i: Int): JsonElement = (this as? JsonArray)?.getOrNull(i) ?: JsonNull

val JsonElement?.str: String? get() = (this as? JsonPrimitive)?.takeIf { it.isString }?.content
val JsonElement?.long: Long? get() = (this as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
val JsonElement?.int: Int? get() = long?.toInt()
val JsonElement?.bool: Boolean? get() = (this as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull
val JsonElement?.arr: List<JsonElement> get() = (this as? JsonArray) ?: emptyList()
val JsonElement?.isNull: Boolean get() = this == null || this is JsonNull

/** A copy with `key` set (or removed, for null). */
fun JsonElement?.with(key: String, value: JsonElement?): JsonObject {
    val m = (this as? JsonObject)?.toMutableMap() ?: mutableMapOf()
    if (value == null || value is JsonNull) m.remove(key) else m[key] = value
    return JsonObject(m)
}

fun Any?.toJson(): JsonElement = when (this) {
    null -> JsonNull
    is JsonElement -> this
    is String -> JsonPrimitive(this)
    is Number -> JsonPrimitive(this)
    is Boolean -> JsonPrimitive(this)
    is List<*> -> JsonArray(map { it.toJson() })
    is Map<*, *> -> JsonObject(entries.associate { it.key.toString() to it.value.toJson() })
    else -> error("not JSON: $this")
}

fun jobj(vararg pairs: Pair<String, Any?>): JsonObject =
    JsonObject(pairs.filter { it.second != null }.associate { it.first to it.second.toJson() })

fun parseJson(text: String): JsonElement = if (text.isBlank()) JsonNull else Json.parseToJsonElement(text)

/**
 * A place in a JSON document that can be read and replaced, like a SwiftUI
 * Binding: editors get one and never know where the value lives.
 */
class JB(private val getter: () -> JsonElement, private val setter: (JsonElement) -> Unit) {
    val value: JsonElement get() = getter()
    fun set(v: JsonElement) = setter(v)

    fun field(key: String) = JB({ getter()[key] }, { setter(getter().with(key, it)) })

    fun index(i: Int) = JB({ getter()[i] }, { v ->
        val l = getter().arr.toMutableList()
        if (i in l.indices) {
            l[i] = v
            setter(JsonArray(l))
        }
    })

    fun text(key: String, d: String = "") = getter()[key].str ?: d
    fun setText(key: String, v: String) = set(getter().with(key, JsonPrimitive(v)))
    fun flag(key: String, d: Boolean) = getter()[key].bool ?: d
    fun setFlag(key: String, v: Boolean) = set(getter().with(key, JsonPrimitive(v)))

    /** A duration field ("1h30m") in seconds. */
    fun seconds(key: String, d: Long) = parseDuration(getter()[key].str ?: "") ?: d
    fun setSeconds(key: String, v: Long) = set(getter().with(key, JsonPrimitive(durationText(v))))
}

/** 10 for "10 videos", a limit that counts them (ADR 0047); null for a time. */
fun videosOf(limit: String): Long? =
    limit.trim().takeIf { it.endsWith("video") || it.endsWith("videos") }?.substringBefore("video")?.trim()?.toLongOrNull()

// MARK: durations, as the rules file writes them

fun parseDuration(text: String): Long? {
    val s = text.trim().lowercase()
    if (s.isEmpty()) return null
    s.toLongOrNull()?.let { return it }
    var total = 0L
    var number = ""
    var sawUnit = false
    for (c in s) {
        if (c.isDigit()) {
            number += c
            continue
        }
        val n = number.toLongOrNull() ?: return null
        total += n * when (c) {
            'd' -> 86400
            'h' -> 3600
            'm' -> 60
            's' -> 1
            else -> return null
        }
        number = ""
        sawUnit = true
    }
    return if (number.isEmpty() && sawUnit) total else null
}

fun durationText(secs: Long): String {
    if (secs == 0L) return "0s"
    var out = ""
    var left = secs
    for ((unit, size) in listOf("h" to 3600L, "m" to 60L, "s" to 1L)) {
        if (left >= size) {
            out += "${left / size}$unit"
            left %= size
        }
    }
    return out
}

/** "1 h 05 min", "12 min", "40 s": for people. */
fun humanDuration(secs: Long): String {
    val h = secs / 3600
    val m = secs % 3600 / 60
    if (h > 0) return if (m > 0) "%d h %02d min".format(h, m) else "$h h"
    if (m > 0) return "$m min"
    return "$secs s"
}

fun humanDuration(secs: Int) = humanDuration(secs.toLong())

/** Time left, rounded up to the minute: a fresh 2 min test reads "2 min". */
fun leftText(secs: Long): String = humanDuration(if (secs >= 60) (secs + 59) / 60 * 60 else secs)

fun dateText(ms: Long): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(ms))

fun slug(s: String): String {
    val folded = Normalizer.normalize(s, Normalizer.Form.NFD).replace(Regex("\\p{M}"), "").lowercase()
    val sb = StringBuilder()
    for (c in folded) {
        if (c in 'a'..'z' || c in '0'..'9') sb.append(c) else if (!sb.endsWith("-")) sb.append('-')
    }
    val t = sb.toString().trim('-').take(40)
    return t.ifEmpty { "item" }
}

/** "https://www.YouTube.com/Shorts/?x" → "youtube.com/shorts": the host, with the path when there is one (ADR 0035). */
fun normalizeSite(s: String): String {
    var t = s.trim().lowercase()
    t.indexOf("://").takeIf { it >= 0 }?.let { t = t.substring(it + 3) }
    t.indexOfFirst { it == '?' || it == '#' }.takeIf { it >= 0 }?.let { t = t.substring(0, it) }
    val slash = t.indexOf('/')
    var host = if (slash >= 0) t.substring(0, slash) else t
    val path = if (slash >= 0) t.substring(slash).trimEnd('/') else ""
    host.indexOf(':').takeIf { it >= 0 }?.let { host = host.substring(0, it) }
    if (host.startsWith("www.")) host = host.substring(4)
    return host.trimEnd('.') + path
}

data class DiffLine(val path: String, val old: String, val new: String)

/** Field-by-field differences between two definitions. */
fun jsonDiff(a: JsonElement, b: JsonElement, path: String = ""): List<DiffLine> {
    if (a == b) return emptyList()
    if (a is JsonObject && b is JsonObject) {
        return (a.keys + b.keys).sorted().flatMap { k ->
            jsonDiff(a[k] ?: JsonNull, b[k] ?: JsonNull, if (path.isEmpty()) k else "$path.$k")
        }
    }
    if (a.isNull && b is JsonObject && path.isEmpty()) {
        return b.keys.sorted().map { DiffLine(it, "—", compact(b[it]!!)) }
    }
    if (b.isNull && a is JsonObject && path.isEmpty()) {
        return a.keys.sorted().map { DiffLine(it, compact(a[it]!!), "—") }
    }
    return listOf(DiffLine(path, compact(a), compact(b)))
}

fun compact(j: JsonElement): String = when {
    j.isNull -> "—"
    j.str != null -> j.str!!
    else -> j.toString()
}
