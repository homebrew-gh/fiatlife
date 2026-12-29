package com.fiatlife.app.ui.screens.dashboard

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.filled.Label
import androidx.compose.material.icons.automirrored.filled.ShowChart
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavController
import androidx.navigation.NavGraph.Companion.findStartDestination
import com.fiatlife.app.domain.model.MonthlyTakeHomeSource
import com.fiatlife.app.domain.model.formatPayoffDate
import com.fiatlife.app.ui.components.*
import com.fiatlife.app.ui.navigation.Screen
import com.fiatlife.app.ui.theme.*
import com.fiatlife.app.ui.viewmodel.DashboardState
import com.fiatlife.app.ui.viewmodel.DashboardViewModel
import com.fiatlife.app.ui.viewmodel.SpendingPace
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Locale
import kotlin.math.abs

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DashboardScreen(
    navController: NavController,
    viewModel: DashboardViewModel = hiltViewModel()
) {
    val state by viewModel.state.collectAsStateWithLifecycle()

    fun openTab(route: String) {
        navController.navigate(route) {
            popUpTo(navController.graph.findStartDestination().id) {
                saveState = true
            }
            launchSingleTop = true
            restoreState = true
        }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        if (!state.hasData) {
            item {
                EmptyState(
                    icon = Icons.Filled.Home,
                    title = "Get started",
                    subtitle = "Set up your paycheck and bills to see leftover cash and what's due."
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { navController.navigate(Screen.Salary.route) }) {
                            Text("Paycheck")
                        }
                        OutlinedButton(onClick = { openTab(Screen.Bills.route) }) {
                            Text("Bills")
                        }
                    }
                }
            }
        } else {
        val looks = looks(
            state,
            openBill = { navController.navigate(Screen.BillDetail.routeWithId(it)) },
            openBills = { openTab(Screen.Bills.route) },
            openTransactions = { id -> viewModel.lookAt(id); openTab(Screen.Spending.route) },
            openPaychecks = { navController.navigate(Screen.Salary.route) }
        )
        if (looks.isNotEmpty()) {
            item { NeedsALookCard(looks) }
        }

        item {
            MonthHeroCard(state, onClick = { navController.navigate(Screen.Salary.route) })
        }

        state.pace?.let { pace ->
            item { SpendingPaceCard(pace, onClick = { openTab(Screen.Spending.route) }) }
        }

        val showBudget = state.hasBudgetTargets || state.takeHomePay > 0
        val showDebt = state.debtAccountCount > 0
        val showHousing = state.housingMonthly > 0.0
        val tiles = buildList<@Composable (Modifier) -> Unit> {
            add { modifier ->
                SnapshotTile(
                    label = "Net worth",
                    value = if (state.hasNetWorthData) state.netWorth.formatCurrency() else "Add accounts",
                    detail = if (state.hasNetWorthData) "Cash ${state.netWorthCash.formatCurrency()}" else null,
                    icon = Icons.AutoMirrored.Filled.ShowChart,
                    onClick = { navController.navigate(Screen.NetWorth.route) },
                    modifier = modifier
                )
            }
            if (showBudget) {
                add { modifier ->
                    SnapshotTile(
                        label = if (state.hasBudgetTargets) "Unbudgeted" else "Budget",
                        value = if (state.hasBudgetTargets) {
                            state.budgetUnbudgeted.formatCurrency()
                        } else {
                            "Set targets"
                        },
                        icon = Icons.Filled.PieChart,
                        onClick = { openTab(Screen.Spending.route) },
                        modifier = modifier
                    )
                }
            }
            if (showDebt) {
                add { modifier ->
                    val freeDate = state.debtFreeDateMs
                    val debtDetail = if (state.debtPayoffFeasible && freeDate != null) {
                        "Free ${formatPayoffDate(freeDate)}"
                    } else {
                        null
                    }
                    SnapshotTile(
                        label = "Debt",
                        value = state.totalDebt.formatCurrency(),
                        detail = debtDetail,
                        icon = Icons.Filled.AccountBalance,
                        onClick = { openTab(Screen.Accounts.route) },
                        modifier = modifier
                    )
                }
            }
            if (showHousing) {
                add { modifier ->
                    SnapshotTile(
                        label = "Housing (PITI)",
                        value = state.housingMonthly.formatCurrency(),
                        icon = Icons.Filled.Home,
                        onClick = {
                            val id = state.mortgageAccountId
                            if (id != null) {
                                navController.navigate(Screen.DebtDetail.routeWithId(id))
                            } else {
                                openTab(Screen.Accounts.route)
                            }
                        },
                        modifier = modifier
                    )
                }
            }
        }
        // Four tiles don't fit one row on a phone; use a 2×2 grid.
        val tileRows = if (tiles.size == 4) tiles.chunked(2) else listOf(tiles)
        item {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                tileRows.forEach { row ->
                    Row(
                        modifier = Modifier.fillMaxWidth().height(IntrinsicSize.Min),
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        row.forEach { tile -> tile(Modifier.weight(1f).fillMaxHeight()) }
                    }
                }
            }
        }

        if (state.upcomingBills.isNotEmpty()) {
            item {
                SectionCard(
                    title = "Due soon",
                    icon = Icons.Filled.Receipt,
                    action = {
                        TextButton(onClick = { openTab(Screen.Bills.route) }) {
                            Text("View all")
                        }
                    }
                ) {
                    state.upcomingBills.forEach { bill ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    navController.navigate(Screen.BillDetail.routeWithId(bill.id))
                                }
                                .padding(vertical = 4.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = bill.name,
                                    style = MaterialTheme.typography.bodyMedium,
                                    fontWeight = FontWeight.Medium
                                )
                                Text(
                                    text = bill.subcategoryName,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                                if (bill.dueDateText.isNotEmpty()) {
                                    Text(
                                        text = bill.dueDateText,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = if (bill.isPastDue)
                                            MaterialTheme.colorScheme.error
                                        else
                                            MaterialTheme.colorScheme.primary
                                    )
                                }
                            }
                            MoneyText(
                                amount = bill.amountDue,
                                style = MaterialTheme.typography.bodyLarge
                            )
                        }
                        if (bill != state.upcomingBills.last()) {
                            HorizontalDivider(modifier = Modifier.padding(vertical = 2.dp))
                        }
                    }
                }
            }
        }

        item {
            SectionCard(
                title = "Goal",
                icon = Icons.Filled.Flag,
                onClick = { navController.navigate(Screen.Goals.route) }
            ) {
                val goal = state.primaryGoal
                if (state.goalCount == 0) {
                    Text(
                        text = "No goals yet. Add your first goal.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                } else if (goal == null) {
                    Text(
                        text = "All goals complete.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            text = goal.name,
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Medium
                        )
                        Text(
                            text = "${goal.currentAmount.formatCurrency()} / ${goal.targetAmount.formatCurrency()}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        ProgressBar(
                            progress = (goal.progressPercent / 100).toFloat(),
                            color = ProfitGreen
                        )
                        Text(
                            text = "%.1f%% complete".format(goal.progressPercent),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }
        }
        }

        item { Spacer(modifier = Modifier.height(80.dp)) }
    }
}

/** One thing on Home that waits for the person, and where to settle it. */
private class Look(val icon: ImageVector, val urgent: Boolean, val title: String, val detail: String, val open: () -> Unit)

private const val LOOKS_OF_A_KIND = 3

private fun looks(
    state: DashboardState,
    openBill: (String) -> Unit,
    openBills: () -> Unit,
    openTransactions: (String?) -> Unit,
    openPaychecks: () -> Unit
): List<Look> = buildList {
    state.pastDue.take(LOOKS_OF_A_KIND).forEach { b ->
        val due = b.dueMs?.let { ", was due ${shortDay(it)}" }.orEmpty()
        add(Look(Icons.Filled.Warning, true, "${b.name} is past due", b.amount.formatCurrency() + due) { openBill(b.id) })
    }
    (state.pastDue.size - LOOKS_OF_A_KIND).takeIf { it > 0 }?.let {
        add(Look(Icons.Filled.Warning, true, if (it == 1) "1 more bill is past due" else "$it more bills are past due", "See them under Bills", openBills))
    }
    state.looksPaid.take(LOOKS_OF_A_KIND).forEach { t ->
        add(Look(Icons.Filled.Check, false, "${t.suggestedBillName} looks paid", "${abs(t.amount).formatCurrency()} to ${t.name}. Mark it?") { openTransactions(t.id) })
    }
    (state.looksPaid.size - LOOKS_OF_A_KIND).takeIf { it > 0 }?.let {
        add(Look(Icons.Filled.Check, false, if (it == 1) "1 more bill looks paid" else "$it more bills look paid", "See them under Spending") { openTransactions(null) })
    }
    state.newPrices.take(LOOKS_OF_A_KIND).forEach { (bill, t) ->
        add(Look(Icons.Filled.AttachMoney, false, "$bill has a new price", "${abs(t.amount).formatCurrency()}, was ${t.oldPrice!!.formatCurrency()}. Update it?") { openTransactions(t.id) })
    }
    if (state.unsorted > 0) {
        val title = if (state.unsorted == 1) "1 transaction needs a category" else "${state.unsorted} transactions need a category"
        add(Look(Icons.AutoMirrored.Filled.Label, false, title, "From this month and last") { openTransactions(null) })
    }
    if (state.missingPaycheckCount > 0) {
        val title = if (state.missingPaycheckCount == 1) "1 paycheck isn't logged" else "${state.missingPaycheckCount} paychecks aren't logged"
        add(Look(Icons.Filled.AttachMoney, false, title, "Log it to keep this year's figures right", openPaychecks))
    }
}

private fun shortDay(ms: Long): String =
    Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("MMM d", Locale.US))

@Composable
private fun NeedsALookCard(looks: List<Look>) {
    val colors = MaterialTheme.colorScheme
    AppCard {
        Text(
            "Needs a look",
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp)
        )
        looks.forEachIndexed { i, look ->
            if (i > 0) HorizontalDivider(Modifier.padding(horizontal = 16.dp))
            Row(
                modifier = Modifier.fillMaxWidth().clickable(onClick = look.open).padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(
                    modifier = Modifier.size(36.dp).clip(CircleShape).background(if (look.urgent) colors.errorContainer else colors.tertiaryContainer),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(look.icon, contentDescription = null, modifier = Modifier.size(20.dp), tint = if (look.urgent) colors.onErrorContainer else colors.onTertiaryContainer)
                }
                Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                    Text(look.title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                    Text(look.detail, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
                }
                Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = colors.onSurfaceVariant)
            }
        }
        Spacer(Modifier.height(4.dp))
    }
}

@Composable
private fun MonthHeroCard(state: DashboardState, onClick: () -> Unit) {
    val onContainer = MaterialTheme.colorScheme.onPrimaryContainer
    Card(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.extraLarge,
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.primaryContainer
        )
    ) {
        Column(modifier = Modifier.fillMaxWidth().padding(20.dp)) {
            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom) {
                Column(modifier = Modifier.weight(1f)) {
                    Text("After bills", style = MaterialTheme.typography.labelLarge, color = onContainer)
                    MoneyText(
                        amount = state.monthlyDisposable,
                        style = MaterialTheme.typography.headlineMedium,
                        color = if (state.monthlyDisposable >= 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error
                    )
                }
                Column(horizontalAlignment = Alignment.End) {
                    Text("Take-home", style = MaterialTheme.typography.labelLarge, color = onContainer)
                    MoneyText(amount = state.takeHomePay, style = MaterialTheme.typography.titleLarge, color = onContainer)
                }
            }
            val pay = when {
                !state.hasSalary && !state.mine -> "Their pay isn't shared."
                !state.hasSalary -> "Add your paycheck to estimate take-home."
                state.monthlyTakeHomeSource == MonthlyTakeHomeSource.LOGGED ->
                    "Pay from ${state.monthlyLoggedPaycheckCount} logged paycheck${if (state.monthlyLoggedPaycheckCount == 1) "" else "s"}."
                state.monthlyTakeHomeSource == MonthlyTakeHomeSource.MIXED -> "Pay so far, and the rest at base pay."
                else -> "Pay estimated from your current rate."
            }
            val bills = if (state.monthlyBills > 0.0) "Bills are ${state.monthlyBills.formatCurrency()} this month. " else ""
            val others = if (state.othersTakeHome > 0.0) " Includes ${state.othersTakeHome.formatCurrency()} from the rest of the household." else ""
            Spacer(Modifier.height(8.dp))
            Text(bills + pay + others, style = MaterialTheme.typography.bodySmall, color = onContainer.copy(alpha = 0.8f))
        }
    }
}

/** This month's everyday spending beside last month's, day by day. */
@Composable
private fun SpendingPaceCard(pace: SpendingPace, onClick: () -> Unit) {
    val named = { m: YearMonth -> m.month.getDisplayName(TextStyle.FULL, Locale.US) }
    val month = named(pace.month)
    val last = named(pace.month.minusMonths(1))
    SectionCard(title = "$month spending", action = { Text("Open", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary) }, onClick = onClick) {
        Row {
            Text(pace.spent.formatCurrency(), style = MaterialTheme.typography.headlineSmall, modifier = Modifier.alignByBaseline())
            Spacer(Modifier.width(8.dp))
            Text(
                if (abs(pace.gap) < 1) "level with $last" else "${abs(pace.gap).formatCurrency()} ${if (pace.gap > 0) "more" else "less"} than $last by now",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.alignByBaseline()
            )
        }
        Spacer(Modifier.height(12.dp))
        PaceChart(
            soFar = pace.soFar,
            before = pace.before,
            description = "Everyday spending added up by day: ${pace.spent.formatCurrency()} so far in $month, ${pace.before.last().formatCurrency()} in all of $last"
        )
        Spacer(Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
            ChartKey(MaterialTheme.colorScheme.primary, month)
            ChartKey(MaterialTheme.colorScheme.outline, last)
        }
        Spacer(Modifier.height(4.dp))
        val unsorted = when (pace.unsorted) { 0 -> ""; 1 -> " 1 not sorted yet isn't counted."; else -> " ${pace.unsorted} not sorted yet aren't counted." }
        Text("Without bills and saving.$unsorted", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun ChartKey(color: Color, name: String) = Row(verticalAlignment = Alignment.CenterVertically) {
    Box(Modifier.size(width = 16.dp, height = 3.dp).clip(CircleShape).background(color))
    Spacer(Modifier.width(8.dp))
    Text(name, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun SnapshotTile(
    label: String,
    value: String,
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    detail: String? = null
) {
    AppCard(
        onClick = onClick,
        modifier = modifier
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(16.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.size(16.dp)
                )
                Spacer(modifier = Modifier.width(6.dp))
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(modifier = Modifier.height(8.dp))
            Text(
                text = value,
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
            if (detail != null) {
                Text(
                    text = detail,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}
