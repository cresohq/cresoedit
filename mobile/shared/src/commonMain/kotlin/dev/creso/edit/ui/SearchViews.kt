package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.SearchHit
import dev.creso.edit.api.SnippetPart
import dev.creso.edit.live.ChatRef
import dev.creso.edit.session.ChatSearch
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.SearchState

/** The search field above the chats. Going back empties it, which brings the list back. */
@Composable
fun SearchField(search: ChatSearch) {
    val focus = LocalFocusManager.current
    val keyboard = WindowInsets.ime
    val density = LocalDensity.current
    OutlinedTextField(
        search.query, search::type,
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
        placeholder = { Text("Search chats and archive") },
        leadingIcon = { Icon(Icons.Search, null, Modifier.size(20.dp), Creso.colors.muted) },
        trailingIcon = if (search.query.isEmpty()) null else ({ IconAction(Icons.Close, "Clear search", {
                search.clear()
                focus.clearFocus()
            }) }),
        singleLine = true,
        shape = RoundedCornerShape(16.dp),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
    )
    BackHandler(enabled = search.query.isNotEmpty()) {
        // Android asks this handler before the keyboard, which has to close first.
        if (keyboard.getBottom(density) > 0) focus.clearFocus() else search.clear()
    }
}

@Composable
fun SearchResultList(session: ComputerSession, state: SearchState) {
    val search = session.search
    Box(Modifier.fillMaxSize().closesKeyboard(onDrag = true)) {
        when (state) {
            SearchState.Running -> Status("Searching chats…") { CircularProgressIndicator(color = Creso.colors.accent) }
            SearchState.NoConnection -> Status("No connection to the computer. Chats are searched there.") {
                FilledAction("Try Again", search::retry)
            }
            is SearchState.Failed -> Status(state.message) { FilledAction("Try Again", search::retry) }
            is SearchState.Found ->
                if (state.results.hits.isEmpty()) Status("No chats match “${search.query.trim()}”.") {} else Hits(session, state)
        }
    }
}

@Composable
private fun Status(text: String, content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
    ) {
        EmptyState(text)
        content()
    }
}

@Composable
private fun Hits(session: ComputerSession, found: SearchState.Found) {
    val hits = found.results.hits
    LazyColumn(Modifier.fillMaxSize(), found.scroll, contentPadding = ListPadding, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(hits, key = { it.chatId }) { hit ->
            val ref = ChatRef(found.workspace, hit.chatId)
            HitCard(hit, session.search.isArchived(found.workspace, hit), session.openChat?.ref == ref) {
                session.openChat(ref, hit.messageIndex)
            }
        }
        if (found.results.more) note("more", "These are the first ${hits.size} chats, and more match. Add a word to narrow the search.")
    }
}

@Composable
private fun HitCard(hit: SearchHit, archived: Boolean, selected: Boolean, onClick: () -> Unit) {
    val times = LocalApp.current.times
    Column(
        Modifier.fillMaxWidth().clip(CardShape).background(Creso.colors.surface)
            .border(1.dp, if (selected) Creso.colors.accent else Creso.colors.border, CardShape)
            .clickable(onClick = onClick).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                hit.title.ifEmpty { "Untitled chat" }, Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
            if (archived) Chip("Archived")
        }
        val matches = if (hit.matchingMessages > 1) "${hit.matchingMessages} messages" else null
        Muted(listOfNotNull(hit.providerLabel, times.day(hit.updatedAtSecs), matches).joinToString(" · "))
        Text(highlighted(hit.snippet), style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun highlighted(snippet: List<SnippetPart>): AnnotatedString {
    val match = SpanStyle(fontWeight = FontWeight.Bold, background = Creso.colors.accent.soft())
    return remember(snippet, match) {
        buildAnnotatedString {
            for (part in snippet) if (part.match) withStyle(match) { append(part.text) } else append(part.text)
        }
    }
}
