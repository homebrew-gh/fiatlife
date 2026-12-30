package com.fiatlife.app.ui.navigation

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.navigation.NavController
import androidx.navigation.NavGraph.Companion.findStartDestination

private const val ADD = "add"

/** Go to a tab and have it open its form for a new record. */
fun NavController.openToAdd(tab: Screen) {
    // From a screen inside that tab, going back is enough.
    if (!popBackStack(tab.route, inclusive = false)) navigate(tab.route) {
        popUpTo(graph.findStartDestination().id) { saveState = true }
        launchSingleTop = true
    }
    currentBackStackEntry?.savedStateHandle?.set(ADD, true)
}

/** Opens the form when another screen asked for it with [openToAdd], once. */
@Composable
fun WhenAskedToAdd(navController: NavController, open: () -> Unit) = LaunchedEffect(Unit) {
    if (navController.currentBackStackEntry?.savedStateHandle?.remove<Boolean>(ADD) == true) open()
}
