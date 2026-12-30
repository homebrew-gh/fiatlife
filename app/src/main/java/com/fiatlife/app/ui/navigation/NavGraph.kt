package com.fiatlife.app.ui.navigation

import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.NavType
import androidx.navigation.navArgument
import com.fiatlife.app.ui.components.AppBanner
import com.fiatlife.app.ui.components.LocalRecordsHere
import com.fiatlife.app.ui.components.PersonSwitch
import com.fiatlife.app.ui.components.RecordsHere
import com.fiatlife.app.ui.components.SyncStatusBar
import com.fiatlife.app.ui.navigation.Screen
import com.fiatlife.app.ui.screens.bills.BillDetailScreen
import com.fiatlife.app.ui.screens.bills.BillsScreen
import com.fiatlife.app.ui.screens.bills.CompanyHistoryDetailScreen
import com.fiatlife.app.ui.screens.bills.CompanyHistoryScreen
import com.fiatlife.app.ui.screens.spending.SpendingScreen
import com.fiatlife.app.ui.screens.dashboard.DashboardScreen
import com.fiatlife.app.ui.screens.debt.DebtDetailScreen
import com.fiatlife.app.ui.screens.debt.DebtPlannerScreen
import com.fiatlife.app.ui.screens.accounts.AccountsScreen
import com.fiatlife.app.ui.screens.goals.GoalsScreen
import com.fiatlife.app.ui.screens.networth.NetWorthScreen
import com.fiatlife.app.ui.screens.salary.SalaryScreen
import com.fiatlife.app.ui.screens.settings.SettingsScreen
import com.fiatlife.app.ui.screens.settings.StuckScreen
import com.fiatlife.app.ui.viewmodel.MainAppViewModel

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FiatLifeNavGraph(onChangeAddress: () -> Unit) {
    val main: MainAppViewModel = hiltViewModel()
    val mainState by main.state.collectAsStateWithLifecycle()
    val navController = rememberNavController()
    val navBackStackEntry by navController.currentBackStackEntryAsState()
    val currentDestination = navBackStackEntry?.destination
    val currentScreen = Screen.fromRoute(currentDestination?.route)
    val hideGlobalTopBar = currentScreen == Screen.BillDetail ||
        currentScreen == Screen.DebtDetail ||
        currentScreen == Screen.DebtPlanner ||
        currentScreen == Screen.NetWorth ||
        currentScreen == Screen.CompanyHistory ||
        currentScreen == Screen.CompanyHistoryDetail

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            if (!hideGlobalTopBar) {
                MainAppTopBar(
                    title = currentScreen?.title ?: "FiatLife",
                    subtitle = currentScreen?.subtitle?.takeIf { it.isNotBlank() } ?: "Your financial dashboard",
                    onSettingsClick = { navController.navigate(Screen.Settings.route) },
                    onBack = if (currentScreen in Screen.backButtonScreens) {
                        { navController.popBackStack() }
                    } else null
                )
            }
        },
        bottomBar = {
            NavigationBar(
                containerColor = MaterialTheme.colorScheme.surface,
                contentColor = MaterialTheme.colorScheme.onSurface
            ) {
                val activeTab = Screen.parentTab(currentScreen)
                Screen.bottomNavItems.forEach { screen ->
                    val selected = activeTab == screen

                    NavigationBarItem(
                        icon = {
                            Icon(
                                imageVector = if (selected) screen.selectedIcon else screen.unselectedIcon,
                                contentDescription = screen.title
                            )
                        },
                        label = { Text(screen.title) },
                        selected = selected,
                        onClick = {
                            val isOnNonTabScreen = currentDestination?.route != null &&
                                currentDestination?.route != screen.route &&
                                !Screen.bottomNavItems.any { it.route == currentDestination?.route }
                            if (isOnNonTabScreen) {
                                navController.popBackStack()
                            }
                            navController.navigate(screen.route) {
                                popUpTo(navController.graph.findStartDestination().id) {
                                    saveState = true
                                }
                                launchSingleTop = true
                                restoreState = true
                            }
                        },
                        colors = NavigationBarItemDefaults.colors(
                            selectedIconColor = MaterialTheme.colorScheme.primary,
                            selectedTextColor = MaterialTheme.colorScheme.primary,
                            indicatorColor = MaterialTheme.colorScheme.primaryContainer
                        )
                    )
                }
            }
        }
    ) { innerPadding ->
        Column(modifier = Modifier.padding(innerPadding)) {
            val review = { navController.navigate(Screen.Stuck.route) { launchSingleTop = true } }
            if (!hideGlobalTopBar && currentScreen != Screen.Stuck) MainAppSyncBar(review)
            if (currentScreen in Screen.personScreens) PersonBar()
            val records = RecordsHere(
                arrived = mainState.hasData,
                problem = mainState.problem,
                only = mainState.people.firstOrNull { it.id == mainState.person }?.name?.takeIf { currentScreen in Screen.personScreens || currentScreen == Screen.Spending },
                showEveryone = { main.show(null) }
            )
            CompositionLocalProvider(LocalRecordsHere provides records) { NavHost(
                navController = navController,
                startDestination = Screen.Dashboard.route,
                modifier = Modifier.weight(1f)
            ) {
                composable(Screen.Dashboard.route) {
                    DashboardScreen(navController = navController)
                }
                composable(Screen.Salary.route) {
                    SalaryScreen()
                }
                composable(Screen.Bills.route) {
                    BillsScreen(navController = navController)
                }
                composable(Screen.CompanyHistory.route) {
                    CompanyHistoryScreen(navController = navController)
                }
                composable(Screen.Accounts.route) {
                    AccountsScreen(navController = navController)
                }
                composable(Screen.DebtPlanner.route) {
                    DebtPlannerScreen(navController = navController)
                }
                composable(Screen.NetWorth.route) {
                    NetWorthScreen(navController = navController)
                }
                composable(Screen.Goals.route) {
                    GoalsScreen()
                }
                composable(Screen.Spending.route) {
                    SpendingScreen()
                }
                composable(Screen.Settings.route) {
                    SettingsScreen(onChangeAddress)
                }
                composable(Screen.Stuck.route) {
                    StuckScreen()
                }
                composable(
                    route = Screen.BillDetail.route,
                    arguments = listOf(navArgument("billId") { type = NavType.StringType })
                ) {
                    BillDetailScreen(navController = navController)
                }
                composable(
                    route = Screen.DebtDetail.route,
                    arguments = listOf(navArgument("accountId") { type = NavType.StringType })
                ) {
                    DebtDetailScreen(navController = navController)
                }
                composable(
                    route = Screen.CompanyHistoryDetail.route,
                    arguments = listOf(
                        navArgument("companyKey") { type = NavType.StringType },
                        navArgument("companyName") { type = NavType.StringType }
                    )
                ) { backStackEntry ->
                    val companyKey = android.net.Uri.decode(
                        backStackEntry.arguments?.getString("companyKey").orEmpty()
                    )
                    val companyName = android.net.Uri.decode(
                        backStackEntry.arguments?.getString("companyName").orEmpty()
                    )
                    CompanyHistoryDetailScreen(
                        navController = navController,
                        companyKey = companyKey,
                        companyName = companyName
                    )
                }
            } }
            // These screens draw their own top bar, up under the clock.
            if (hideGlobalTopBar) MainAppSyncBar(review)
        }
    }
}

@Composable
private fun MainAppTopBar(
    title: String,
    subtitle: String,
    onSettingsClick: () -> Unit,
    onBack: (() -> Unit)?
) {
    val mainViewModel: MainAppViewModel = hiltViewModel()
    val mainState by mainViewModel.state.collectAsStateWithLifecycle()

    Surface(
        modifier = Modifier.windowInsetsPadding(WindowInsets.statusBars),
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 2.dp
    ) {
        AppBanner(
            title = title,
            subtitle = subtitle,
            isConnected = mainState.isConnected,
            hasData = mainState.hasData,
            isSyncing = mainState.isSyncing,
            onSyncClick = mainViewModel::sync,
            onBack = onBack,
            actions = {
                IconButton(onClick = onSettingsClick) {
                    Icon(Icons.Filled.Settings, contentDescription = "Settings")
                }
            }
        )
    }
}

@Composable
private fun MainAppSyncBar(onReview: () -> Unit) {
    val mainViewModel: MainAppViewModel = hiltViewModel()
    val mainState by mainViewModel.state.collectAsStateWithLifecycle()
    SyncStatusBar(mainState.waiting, mainState.stuck, mainState.problem, onReview)
}

/** Whose figures to show, for screens that can show one person's. */
@Composable
fun PersonBar() {
    val mainViewModel: MainAppViewModel = hiltViewModel()
    val mainState by mainViewModel.state.collectAsStateWithLifecycle()
    PersonSwitch(mainState.people, mainState.person, mainState.me, mainViewModel::show)
}
