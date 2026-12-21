package com.fiatlife.app

import android.app.Application
import androidx.hilt.work.HiltWorkerFactory
import androidx.work.Configuration
import androidx.work.WorkManager
import com.fiatlife.app.data.notification.BillNotificationManager
import com.fiatlife.app.data.repository.BtcPriceRepository
import com.fiatlife.app.data.server.Syncer
import dagger.hilt.android.HiltAndroidApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import javax.inject.Inject

@HiltAndroidApp
class FiatLifeApp : Application(), Configuration.Provider {

    @Inject lateinit var workerFactory: HiltWorkerFactory
    @Inject lateinit var billNotificationManager: BillNotificationManager
    @Inject lateinit var syncer: Syncer
    @Inject lateinit var btcPrice: BtcPriceRepository

    override val workManagerConfiguration: Configuration
        get() = Configuration.Builder()
            .setWorkerFactory(workerFactory)
            .build()

    override fun onCreate() {
        super.onCreate()
        billNotificationManager.createChannel()
        // The server fetches SimpleFIN balances now. Phones updated from the relay app still have this queued.
        WorkManager.getInstance(this).cancelUniqueWork("simplefin_sync")
        syncer.start()
        CoroutineScope(SupervisorJob() + Dispatchers.Default).launch { btcPrice.keepFresh(syncer.state) }
    }
}
