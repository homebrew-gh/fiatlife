package com.fiatlife.app.ui.screens.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fiatlife.app.ui.components.SectionCard
import com.fiatlife.app.ui.viewmodel.StuckViewModel

/** Changes this phone couldn't hand over by itself, each with both sides to choose from. */
@Composable
fun StuckScreen(viewModel: StuckViewModel = hiltViewModel()) {
    val changes by viewModel.changes.collectAsStateWithLifecycle()
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        problem?.let { item { Text(it, color = MaterialTheme.colorScheme.error) } }
        if (changes?.isEmpty() == true) item { Text("Nothing to review. Every change on this phone is on your server or on its way.") }
        items(changes.orEmpty(), key = { "${it.key.type}/${it.key.id}" }) { c ->
            SectionCard(title = c.name) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(c.what, style = MaterialTheme.typography.bodyMedium)
                    c.differences.forEach { d ->
                        Column {
                            Text(d.field, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                Text("Mine: ${d.mine}", Modifier.weight(1f))
                                Text("Theirs: ${d.theirs}", Modifier.weight(1f))
                            }
                        }
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { viewModel.keepMine(c.key) }, modifier = Modifier.weight(1f)) { Text(c.keep) }
                        OutlinedButton(onClick = { viewModel.useTheirs(c.key) }, modifier = Modifier.weight(1f)) { Text(c.drop) }
                    }
                }
            }
        }
    }
}
