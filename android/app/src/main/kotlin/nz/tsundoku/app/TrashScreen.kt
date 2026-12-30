package nz.tsundoku.app

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.DeleteForever
import androidx.compose.material.icons.outlined.RestoreFromTrash
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** Novels taken out of the library, to be restored or deleted for good. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen(backend: Backend, navigator: Navigator) {
    val trash = rememberLoader(backend, refreshOn = setOf(Change.Library)) { call<List<TrashedNovel>> { trash() } }
    var deleting by remember { mutableStateOf<TrashedNovel?>(null) }
    val (scope, snackbar) = rememberActions()

    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = { BackButton { navigator.back() } },
                title = { Text("Trash") },
            )
        },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        Loaded(trash, Modifier.padding(padding)) { novels ->
            if (novels.isEmpty()) {
                Message(
                    title = "The trash is empty",
                    text = "Novels you move to the trash stay here until you restore them or delete them permanently.",
                    modifier = Modifier.padding(padding),
                    icon = Icons.Outlined.Delete,
                )
                return@Loaded
            }
            LazyColumn(Modifier.fillMaxSize().padding(padding)) {
                items(novels, key = { it.key }) { novel ->
                    ListItem(
                        headlineContent = { Text(novel.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            val chapters = if (novel.chapters == 1) "1 chapter" else "${novel.chapters} chapters"
                            Text("$chapters · moved here ${relativeTime(novel.trashedMs)}")
                        },
                        trailingContent = {
                            Row {
                                IconButton(onClick = {
                                    scope.act(snackbar, success = "Back in the library") {
                                        backend.perform { restoreNovel(novel.key) }
                                    }
                                }) {
                                    Icon(Icons.Outlined.RestoreFromTrash, contentDescription = "Restore")
                                }
                                IconButton(onClick = { deleting = novel }) {
                                    Icon(
                                        Icons.Outlined.DeleteForever,
                                        contentDescription = "Delete permanently",
                                        tint = MaterialTheme.colorScheme.error,
                                    )
                                }
                            }
                        },
                    )
                }
            }
        }
    }
    deleting?.let { novel ->
        DeleteDialog(novel, onDismiss = { deleting = null }) { files ->
            deleting = null
            scope.act(snackbar) { backend.perform { purgeNovel(novel.key, files) } }
        }
    }
}

/** Asks whether to delete a novel for good, and its text files with it if it has any. */
@Composable
private fun DeleteDialog(novel: TrashedNovel, onDismiss: () -> Unit, onDelete: (files: Boolean) -> Unit) {
    var files by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Delete permanently?") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "“${novel.displayTitle}” will be deleted with its chapters, translations, names and reading " +
                        "places, here and on every device this library syncs with. This can't be undone.",
                )
                if (novel.folder != null) {
                    Row(
                        Modifier.fillMaxWidth().toggleable(files, role = Role.Checkbox) { files = it },
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Checkbox(checked = files, onCheckedChange = null, modifier = Modifier.padding(vertical = 12.dp))
                        Text("Also delete its folder of text files on this device")
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onDelete(files) },
                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
            ) { Text("Delete") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
