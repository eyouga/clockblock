// The control center's state, as on macOS (ControlCenter.swift): it edits a
// draft of the desired bundle and saves it like `clockblockctl apply`:
// stricter changes apply at once, looser ones wait (shown before saving).

package org.clockblock.android.ui

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.clockblock.android.AppCatalog
import org.clockblock.android.ClockblockApp
import org.clockblock.android.CoreFailure
import org.clockblock.android.Enforcement
import org.clockblock.android.PartsService
import org.clockblock.android.JB
import org.clockblock.android.arr
import org.clockblock.android.get
import org.clockblock.android.int
import org.clockblock.android.isNull
import org.clockblock.android.jobj
import org.clockblock.android.bool
import org.clockblock.android.long
import org.clockblock.android.slug
import org.clockblock.android.str
import org.clockblock.android.videosOf
import org.clockblock.android.with

enum class Tab(val title: String) { Today("Today"), ScreenTime("Screen time"), Rules("Rules"), More("More") }

enum class Span(val title: String, val days: Int) { Day("Day", 1), Week("Week", 7), Month("Month", 30) }

/** A page pushed over the tabs. */
sealed interface Page {
    data class Rule(val id: String) : Page
    data class Category(val id: String) : Page
    data object Categories : Page
    data object Changes : Page
    data object Settings : Page
    data object Server : Page
    data object Timeline : Page
}

/** What saving would do, from a dry run. */
data class ReviewReport(
    val text: String?, // an imported file, or null for the draft
    val applied: List<JsonElement>,
    val waiting: List<JsonElement>,
    val withdrawn: List<String>,
) {
    val isEmpty get() = applied.isEmpty() && waiting.isEmpty() && withdrawn.isEmpty()
}

val weekdays = listOf("mon", "tue", "wed", "thu", "fri", "sat", "sun")

class ControlCenter(app: Application) : AndroidViewModel(app) {
    private val host = ClockblockApp.of(app).host

    var tab by mutableStateOf(Tab.Today)
    val pages = mutableStateListOf<Page>()
    var status by mutableStateOf<JsonElement>(JsonNull)
    var current by mutableStateOf<JsonElement>(JsonNull)
    /** Current state plus waiting changes: what the owner asked for. */
    var desired by mutableStateOf<JsonElement>(JsonNull)
    var draft by mutableStateOf<JsonElement>(JsonNull)
    var presets by mutableStateOf<List<JsonElement>>(emptyList())
    var history by mutableStateOf<List<JsonElement>>(emptyList())
    var screen by mutableStateOf<JsonElement>(JsonNull)
    var todayScreen by mutableStateOf<JsonElement>(JsonNull)
    var span by mutableStateOf(Span.Day)
        private set
    /** Last day of the shown range; null = today. */
    var endDay by mutableStateOf<Int?>(null)
        private set
    /** `timeline.get` and `timeline.settings` (ADR 0043). */
    var timeline by mutableStateOf<JsonElement>(JsonNull)
        private set
    var timelineSettings by mutableStateOf<JsonElement>(JsonNull)
        private set

    /** The day shown; null = today. */
    var timelineDay by mutableStateOf<Int?>(null)
        private set

    /** Also visits under a minute. */
    var timelineShort by mutableStateOf(false)
        private set

    /** Whose timeline and screen time: `all`, `this` or another device's id. */
    var timelineDevice by mutableStateOf("all")
        private set

    /** `history.status`: whether the devices share their timelines. */
    var sharing by mutableStateOf<JsonElement>(JsonNull)
        private set
    var sharingBusy by mutableStateOf(false)
        private set

    /** Deleting reaches further than this phone. */
    val historyElsewhere: Boolean get() = sharing["sharing"].bool == true || sharing["devices"].arr.isNotEmpty()
    var review by mutableStateOf<ReviewReport?>(null)
    var error by mutableStateOf<String?>(null)
    var saving by mutableStateOf(false)
    var showBypass by mutableStateOf(false)
    var showTest by mutableStateOf(false)
    var showRaw by mutableStateOf(false)

    /** `dev.get`: whether this build has dev mode (ADR 0036). */
    var devAvailable by mutableStateOf(false)
    val devOn: Boolean get() = status["dev_mode"].bool == true
    var tracking by mutableStateOf(false)

    /** Parts of apps (ADR 0045): whether the service is on, and what the rules name. */
    var partsOn by mutableStateOf(false)
    var partsNamed by mutableStateOf<List<String>>(emptyList())

    /** `sync.status` (ADR 0039). */
    var sync by mutableStateOf<JsonElement>(JsonNull)
    val enrolled: Boolean get() = sync["enrolled"].bool == true
    /** Enrolling or syncing on request. */
    var syncing by mutableStateOf(false)
    /** What the last requested sync did. */
    var syncReport by mutableStateOf<String?>(null)

    private var live: Job? = null

    init {
        viewModelScope.launch {
            host.events.collect { e ->
                if (e.method in setOf("state.changed", "notice", "rules.changed")) {
                    refreshStatus()
                    refreshBundle()
                    refreshHistory()
                }
            }
        }
        refreshAll()
    }

    val dirty get() = !draft.isNull && draft != desired
    val pending: List<JsonElement> get() = status["pending"].arr
    val today: Int? get() = todayScreen["today"].int ?: screen["today"].int

    // MARK: navigation

    fun open(p: Page) {
        pages.add(p)
    }

    fun back(): Boolean {
        if (pages.isEmpty()) return false
        pages.removeAt(pages.lastIndex)
        return true
    }

    fun show(t: Tab) {
        pages.clear()
        tab = t
    }

    // MARK: loading

    private suspend fun call(method: String, params: JsonElement = JsonNull): JsonElement? =
        withContext(Dispatchers.IO) {
            try {
                host.call(method, params)
            } catch (e: CoreFailure) {
                withContext(Dispatchers.Main) { error = e.message }
                null
            }
        }

    private suspend fun refreshParts() {
        partsOn = Enforcement.enabled(getApplication(), PartsService::class.java)
        call("state.get")?.let { partsNamed = (it["app_sections"].arr + it["video_apps"].arr).mapNotNull { s -> s.str } }
    }

    fun refreshAll() {
        tracking = Enforcement.enabled(getApplication())
        viewModelScope.launch {
            refreshStatus()
            refreshParts()
            refreshBundle()
            refreshHistory()
            refreshScreen()
            refreshTimelineSettings()
            if (presets.isEmpty()) call("presets.list")?.let { presets = it.arr }
            call("dev.get")?.let { devAvailable = it["available"].bool == true }
        }
    }

    /** Every few seconds while the app is in front. */
    fun startLive() {
        live?.cancel()
        live = viewModelScope.launch {
            while (isActive) {
                tracking = Enforcement.enabled(getApplication())
                refreshStatus()
                refreshParts()
                call("screentime.get", jobj("days" to 1, "device" to "all"))?.let {
                    learnNames(it)
                    todayScreen = it
                }
                if (endDay == null) refreshScreen()
                if (pages.lastOrNull() == Page.Timeline && timelineDay == null) refreshTimeline()
                delay(5000)
            }
        }
    }

    fun stopLive() {
        live?.cancel()
        live = null
    }

    private suspend fun refreshStatus() {
        call("status")?.let { status = it }
        call("sync.status")?.let { sync = it }
        call("history.status")?.let { sharing = it }
    }

    private suspend fun refreshBundle(force: Boolean = false) {
        val j = call("bundle.get") ?: return
        val keepDraft = dirty && !force
        current = j["current"]
        desired = j["desired"]
        if (!keepDraft) draft = desired
    }

    private suspend fun refreshHistory() {
        call("history.list", jobj("limit" to 300))?.let { history = it.arr }
    }

    private suspend fun refreshScreen() {
        checkDevice()
        val params = jobj("days" to span.days, "to" to endDay, "device" to timelineDevice)
        val j = call("screentime.get", params) ?: return
        learnNames(j)
        screen = j
    }

    private fun learnNames(j: JsonElement) {
        AppCatalog.told += (j["names"] as? JsonObject).orEmpty().mapValues { (id, name) -> name.str ?: id }
    }

    /** The device chosen can be gone: left the server, or deleted. */
    private fun checkDevice() {
        val others = sharing["devices"].arr.map { it["id"].str }
        if (timelineDevice !in listOf("all", "this") && timelineDevice !in others) timelineDevice = "all"
    }

    fun setRange(span: Span = this.span, endDay: Int? = this.endDay) {
        this.span = span
        this.endDay = endDay
        viewModelScope.launch { refreshScreen() }
    }

    // MARK: timeline (ADR 0043)

    private suspend fun refreshTimeline() {
        checkDevice()
        val params = jobj("day" to timelineDay, "min_secs" to if (timelineShort) 0 else 60, "device" to timelineDevice)
        val t = call("timeline.get", params) ?: return
        learnNames(t)
        timeline = t
    }

    /** The timeline or screen time, opened: with what the other devices did up to now. */
    fun openTimeline() {
        viewModelScope.launch {
            refreshTimeline()
            refreshScreen()
            if (sharing["sharing"].bool != true) return@launch
            call("history.sync")
            call("history.status")?.let { sharing = it }
            refreshTimeline()
            refreshScreen()
        }
    }

    /** For the whole account: what the server keeps (ADR 0043). */
    fun configureSharing(params: JsonElement) {
        viewModelScope.launch {
            sharingBusy = true
            val s = call("history.configure", params)
            sharingBusy = false
            if (s != null) {
                sharing = s
                openTimeline()
            }
        }
    }

    fun showDevice(id: String) {
        timelineDevice = id
        viewModelScope.launch {
            refreshTimeline()
            refreshScreen()
        }
    }

    fun showDay(day: Int?) {
        timelineDay = day
        viewModelScope.launch { refreshTimeline() }
    }

    fun showShort(on: Boolean) {
        timelineShort = on
        viewModelScope.launch { refreshTimeline() }
    }

    private suspend fun refreshTimelineSettings() {
        timelineSettings = call("timeline.settings") ?: return
    }

    fun configureTimeline(params: JsonElement) {
        viewModelScope.launch {
            timelineSettings = call("timeline.configure", params) ?: return@launch
        }
    }

    fun deleteTimeline(params: JsonElement) {
        viewModelScope.launch {
            call("timeline.delete", params)
            refreshTimeline()
            refreshTimelineSettings()
        }
    }

    // MARK: saving

    fun startReview() = preview(jobj("bundle" to draft), null)

    fun importText(text: String) = preview(jobj("text" to text), text)

    private fun preview(params: JsonElement, text: String?) {
        viewModelScope.launch {
            val rep = call("bundle.preview", params) ?: return@launch
            // Waiting changes that were already waiting keep their due time.
            val key = { j: JsonElement -> "${j["item"].str}@${j["effective_ms"].long}" }
            val known = pending.map(key).toSet()
            review = ReviewReport(
                text = text,
                applied = rep["applied"].arr,
                waiting = rep["pending"].arr.filter { key(it) !in known },
                withdrawn = rep["withdrawn"].arr.mapNotNull { it.str },
            )
        }
    }

    fun save(report: ReviewReport) {
        saving = true
        viewModelScope.launch {
            val params = if (report.text != null) jobj("text" to report.text) else jobj("bundle" to draft)
            val r = call("bundle.apply", params)
            saving = false
            if (r != null) {
                review = null
                refreshBundle(force = true)
                refreshStatus()
                refreshHistory()
            }
        }
    }

    fun discard() {
        draft = desired
    }

    fun cancelPending(id: Long) {
        viewModelScope.launch {
            call("pending.cancel", jobj("id" to id))
            refreshAll()
        }
    }

    suspend fun startBypass(params: JsonElement) {
        withContext(Dispatchers.IO) { host.call("bypass.start", params) }
        refreshStatus()
    }

    fun endBypass() {
        viewModelScope.launch {
            call("bypass.end")
            refreshStatus()
        }
    }

    /** Test blocking (ADR 0034). */
    // MARK: dev mode (ADR 0036)

    fun setDev(on: Boolean) {
        viewModelScope.launch {
            call("dev.set", jobj("on" to on))
            refreshAll()
        }
    }

    fun applyPending(id: Long) {
        viewModelScope.launch {
            call("pending.apply", jobj("id" to id))
            refreshStatus()
            refreshBundle(force = !dirty)
            refreshHistory()
        }
    }

    /** All budgets, or the one `rule` names, back to zero for their current window. */
    fun resetUsage(rule: String? = null) {
        viewModelScope.launch {
            call("usage.reset", jobj("rule" to rule))
            refreshStatus()
        }
    }

    // MARK: server (ADR 0039)

    fun enroll(url: String, code: String, name: String) {
        viewModelScope.launch {
            syncing = true
            syncReport = null
            val r = call("sync.enroll", jobj("url" to url, "code" to code, "name" to name))
            if (r != null) {
                // The first sync sends this phone's rules.
                syncReport = describeSync(call("sync.now"))
            }
            syncing = false
            refreshAll()
        }
    }

    fun syncNow() {
        viewModelScope.launch {
            syncing = true
            syncReport = call("sync.now")?.let { describeSync(it) }
            syncing = false
            refreshAll()
        }
    }

    fun leaveServer() {
        viewModelScope.launch {
            call("sync.leave")
            syncReport = null
            refreshAll()
        }
    }

    private fun describeSync(r: JsonElement?): String? {
        if (r == null) return null
        val message = r["message"].str ?: ""
        return when (r["outcome"].str) {
            null -> "A sync is already under way."
            "synced" -> {
                val joined = when (r["joined"].str) {
                    "import" -> "Joined: this phone's rules are now the server's. "
                    "merge" -> "Joined: merged with the rules already there (everything either had, the stricter version of each). "
                    else -> ""
                }
                val n = r["changed"].arr.size
                joined + if (n == 0) "Synced: nothing new." else "Synced: $n change${if (n == 1) "" else "s"} here (see Changes)."
            }
            "offline" -> "Cannot reach the server ($message). Changes stay queued until it answers."
            "join_required" -> "The server asked for this phone's rules: syncing again."
            else -> message.ifEmpty { "Sync failed." }
        }
    }

    /** The desired state and status as pretty JSON, to debug enforcement. */
    suspend fun rawState(): String {
        val pretty = kotlinx.serialization.json.Json { prettyPrint = true }
        fun text(v: JsonElement?) = v?.let { pretty.encodeToString(JsonElement.serializer(), it) } ?: "—"
        return "// state.get\n${text(call("state.get"))}\n\n// status\n${text(call("status"))}"
    }

    suspend fun startTest(params: JsonElement) {
        withContext(Dispatchers.IO) { host.call("test.start", params) }
        refreshStatus()
    }

    fun endTest() {
        viewModelScope.launch {
            call("test.end")
            refreshStatus()
        }
    }

    suspend fun exportText(): String? = call("bundle.export")?.get("text").str

    // MARK: draft: rules

    val ruleIds: List<String> get() = draft["rules"].arr.mapNotNull { it["id"].str }

    fun rule(id: String): JsonElement = draft["rules"].arr.firstOrNull { it["id"].str == id } ?: JsonNull

    private fun listBinding(list: String, id: String) = JB({
        draft[list].arr.firstOrNull { it["id"].str == id } ?: JsonNull
    }, { new ->
        val l = draft[list].arr.toMutableList()
        val i = l.indexOfFirst { it["id"].str == id }
        if (i >= 0) {
            l[i] = new
            draft = draft.with(list, JsonArray(l))
        }
    })

    fun ruleBinding(id: String) = listBinding("rules", id)

    fun ruleName(id: String): String = rule(id)["name"].str?.takeIf { it.isNotEmpty() } ?: id

    /** The budgets of time: what can be earned on (ADR 0046). */
    val budgetIds: List<String>
        get() = ruleIds.filter { rule(it)["type"].str == "budget" && videosOf(rule(it)["spec"]["limit"].str ?: "") == null }

    fun budgetName(id: String?): String = id?.takeIf { it in budgetIds }?.let(::ruleName) ?: "no budget"

    fun addRule(type: String, target: JsonElement? = null) {
        val id = newRuleId(type)
        val targets = listOfNotNull(target)
        val workdays = listOf("mon", "tue", "wed", "thu", "fri")
        var name: String
        val spec: JsonElement
        when (type) {
            "schedule" -> {
                name = "New schedule"
                spec = jobj(
                    "targets" to targets, "level" to "block",
                    "when" to listOf(jobj("days" to workdays, "start" to "09:00", "end" to "17:00")),
                )
            }
            "focus" -> {
                name = "New focus"
                spec = jobj(
                    "allow_only" to targets, "level" to "block",
                    "when" to listOf(jobj("days" to workdays, "start" to "09:00", "end" to "12:00")),
                )
            }
            "exception" -> {
                name = "New exception"
                spec = jobj("targets" to targets, "level" to "allow")
            }
            "earning" -> {
                name = "New earning"
                spec = jobj(
                    "targets" to targets, "budget" to (budgetIds.firstOrNull() ?: ""),
                    "every" to "10m", "gives" to "5m", "at_most" to "30m",
                )
            }
            else -> {
                name = "New budget"
                spec = jobj("targets" to targets, "limit" to "1h", "window" to "day", "levels" to "default")
            }
        }
        if (target != null) name = "${ruleTitle(type)}: ${targetLabel(target)}"
        val rule = jobj(
            "id" to id, "name" to name, "enabled" to true, "type" to type,
            "schema_version" to 1, "spec" to spec,
        )
        draft = draft.with("rules", JsonArray(draft["rules"].arr + rule))
        pages.clear()
        tab = Tab.Rules
        open(Page.Rule(id))
    }

    fun deleteRule(id: String) {
        draft = draft.with("rules", JsonArray(draft["rules"].arr.filter { it["id"].str != id }))
        pages.removeAll { it == Page.Rule(id) }
    }

    fun moveRule(id: String, by: Int) {
        val l = draft["rules"].arr.toMutableList()
        val i = l.indexOfFirst { it["id"].str == id }
        val j = i + by
        if (i < 0 || j !in l.indices) return
        l.add(j, l.removeAt(i))
        draft = draft.with("rules", JsonArray(l))
    }

    // MARK: draft: categories

    val categoryIds: List<String> get() = draft["categories"].arr.mapNotNull { it["id"].str }

    fun category(id: String): JsonElement = draft["categories"].arr.firstOrNull { it["id"].str == id } ?: JsonNull

    fun categoryBinding(id: String) = listBinding("categories", id)

    fun categoryName(id: String): String {
        val c = category(id)
        c["name"].str?.takeIf { it.isNotEmpty() }?.let { return it }
        template(c["template"].str ?: c["preset"].str)?.get("name").str?.let { return it }
        return id
    }

    // MARK: draft: templates and includes (ADR 0035)

    fun template(id: String?): JsonElement? = id?.let { p -> presets.firstOrNull { it["preset"].str == p } }

    /** Templates grouped, in file order: topics first, then each service. */
    /** Templates pickers offer: the latest version of each. */
    val offeredTemplates: List<JsonElement>
        get() = presets.filter { it["superseded"].bool != true }

    val templateGroups: List<Pair<String, List<JsonElement>>>
        get() = offeredTemplates.groupBy { it["group"].str ?: "Topics" }.toList()

    /** A new category, copied from a template if one is given. */
    fun addCategory(name: String, template: String?, open: Boolean = true): String {
        val id = uniqueId(slug(name.ifEmpty { "category" }), categoryIds.toSet())
        var c: JsonElement = jobj("id" to id, "matchers" to emptyList<Any>())
        if (name.isNotEmpty()) c = c.with("name", JsonPrimitive(name))
        template(template)?.let { t ->
            c = c.with("template", t["preset"]).with("matchers", t["matchers"])
            if (t["excludes"].arr.isNotEmpty()) c = c.with("excludes", t["excludes"])
        }
        draft = draft.with("categories", JsonArray(draft["categories"].arr + c))
        if (open) open(Page.Category(id))
        return id
    }

    /** The draft category copied from this template, if there is one. */
    fun categoryFromTemplate(id: String): String? =
        draft["categories"].arr.firstOrNull { it["template"].str == id }?.get("id").str

    /** Adds a template's matchers and excludes to a category, skipping what it has. */
    fun merge(template: JsonElement, into: String) {
        val b = categoryBinding(into)
        var c = b.value
        for (key in listOf("matchers", "excludes")) {
            val list = c[key].arr.toMutableList()
            template[key].arr.forEach { if (it !in list) list += it }
            if (list.isNotEmpty()) c = c.with(key, JsonArray(list))
        }
        if (c["template"].str == null && c["matchers"].arr.size == template["matchers"].arr.size) {
            c = c.with("template", template["preset"])
        }
        b.set(c)
    }

    /** `id` and every category it includes, directly or not. */
    fun closure(id: String): Set<String> {
        val seen = mutableSetOf<String>()
        val todo = ArrayDeque(listOf(id))
        while (todo.isNotEmpty()) {
            val i = todo.removeLast()
            if (seen.add(i)) todo += category(i)["includes"].arr.mapNotNull { it.str }
        }
        return seen
    }

    /** Categories `id` can include: not itself, nor one that contains it (a loop). */
    fun includable(by: String): List<String> {
        val have = category(by)["includes"].arr.mapNotNull { it.str }.toSet()
        return categoryIds.filter { it != by && it !in have && by !in closure(it) }
    }

    /** Service templates that contain one of the targets (`{app}` or `{domain}`). */
    suspend fun suggest(targets: List<JsonElement>): List<JsonElement> =
        call("presets.suggest", jobj("targets" to targets))?.arr ?: emptyList()

    /** Names of the draft's categories that list this app themselves. */
    fun categoriesListing(app: String): List<String> = categoryIds.filter { cid ->
        category(cid)["matchers"].arr.any { it["kind"].str == "app_id" && it["pattern"].str.equals(app, ignoreCase = true) }
    }.map { categoryName(it) }

    /** "Instagram Lite, instagram.com and 2 more": a template's items besides `except`. */
    fun templateSummary(t: JsonElement, except: List<JsonElement> = emptyList()): String {
        val names = t["matchers"].arr.filter { it !in except }.map { m ->
            val p = m["pattern"].str ?: ""
            if (m["kind"].str == "app_id") AppCatalog.name(p) else p
        }
        return when {
            names.size <= 1 -> names.joinToString()
            names.size <= 3 -> names.dropLast(1).joinToString() + " and " + names.last()
            else -> names.take(2).joinToString() + " and ${names.size - 2} more"
        }
    }

    fun deleteCategory(id: String) {
        draft = draft.with("categories", JsonArray(draft["categories"].arr.filter { it["id"].str != id }))
        pages.removeAll { it == Page.Category(id) }
    }

    /** Adds an app or site to a category (from the screen time lists). */
    fun add(target: JsonElement, toCategory: String) {
        val matcher = target["app"].str?.let { jobj("kind" to "app_id", "pattern" to it) }
            ?: target["domain"].str?.let { jobj("kind" to "domain", "pattern" to it) }
            ?: return
        val b = categoryBinding(toCategory)
        val list = b.value["matchers"].arr
        if (matcher !in list) b.set(b.value.with("matchers", JsonArray(list + matcher)))
    }

    /** The draft's category that lists this app or site itself, if any. */
    fun categoryListing(target: JsonElement): String? =
        categoryIds.firstOrNull { id -> category(id)["matchers"].arr.any { names(it, target) } }

    /** Makes `into` the one category that lists an app or site, or none. */
    fun sort(target: JsonElement, into: String?) {
        categoryIds.filter { it != into }.forEach { other ->
            val b = categoryBinding(other)
            val list = b.value["matchers"].arr
            val rest = list.filterNot { names(it, target) }
            if (rest.size < list.size) b.set(b.value.with("matchers", JsonArray(rest)))
        }
        into?.let { add(target, it) }
    }

    private fun names(matcher: JsonElement, target: JsonElement): Boolean {
        val id = (if (matcher["kind"].str == "app_id") target["app"] else target["domain"]).str
        return id != null && matcher["pattern"].str.equals(id, ignoreCase = true)
    }

    /** Rules whose targets name this category. */
    fun rulesUsing(category: String): List<String> = draft["rules"].arr.filter { r ->
        (r["spec"]["targets"].arr + r["spec"]["allow_only"].arr).any { it["category"].str == category }
    }.mapNotNull { it["id"].str }

    // MARK: settings

    val settings = JB({ draft["settings"] }, { draft = draft.with("settings", it) })

    // MARK: helpers

    /** "Rule “Video, 1 h a day” changed (looser)" from an engine change summary. */
    fun describeChange(j: JsonElement): String {
        val summary = j["summary"].str ?: ""
        val parts = (j["item"].str ?: "").split(" ", limit = 2)
        if (parts.size != 2) return summary
        val (kind, id) = parts
        fun named(list: String): String {
            for (b in listOf(draft, desired, current)) {
                b[list].arr.firstOrNull { it["id"].str == id }?.get("name").str?.takeIf { it.isNotEmpty() }?.let { return it }
            }
            return if (list == "categories") categoryName(id) else id
        }
        val what = when (kind) {
            "rule" -> "Rule “${named("rules")}”"
            "category" -> "Category “${named("categories")}”"
            else -> "Settings"
        }
        val verb = when {
            summary.startsWith("add") -> "added"
            summary.startsWith("remove") -> "removed"
            else -> "changed"
        }
        val dir = when {
            summary.endsWith("(tighten)") -> " (stricter)"
            summary.endsWith("(loosen)") -> " (looser)"
            summary.endsWith("(no effect)") -> " (no effect on limits)"
            else -> ""
        }
        return "$what $verb$dir"
    }

    fun pending(kind: String, id: String): JsonElement? = pending.firstOrNull { it["item"].str == "$kind $id" }

    fun budget(ruleId: String): JsonElement? = status["budgets"].arr.firstOrNull { it["rule"].str == ruleId }

    fun targetLabel(t: JsonElement): String =
        t["category"].str?.let { categoryName(it) }
            ?: t["app"].str?.let { AppCatalog.name(it) }
            ?: t["domain"].str
            ?: "?"

    /**
     * `budget-k7mq2x`: the random part keeps rules made apart, on two devices
     * of one account, from sharing an id; a merge would otherwise take one for
     * a change of the other (ADR 0039). Unambiguous letters and digits only.
     */
    private fun newRuleId(type: String): String {
        val alphabet = "abcdefghijkmnpqrstuvwxyz23456789"
        val suffix = (1..6).map { alphabet.random() }.joinToString("")
        return uniqueId("$type-$suffix", ruleIds.toSet())
    }

    private fun uniqueId(base: String, taken: Set<String>): String {
        var n = 1
        var id = base
        while (id in taken) {
            n += 1
            id = "$base-$n"
        }
        return id
    }
}
