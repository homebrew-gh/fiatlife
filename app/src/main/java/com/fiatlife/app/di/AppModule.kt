package com.fiatlife.app.di

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.preferencesDataStore
import com.fiatlife.app.data.notification.BillNotificationManager
import com.fiatlife.app.data.security.PinPrefs
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import kotlinx.serialization.json.Json
import javax.inject.Singleton

/** The relay app's settings are still in this file, a pasted key among them. Nothing reads or clears those: the key may be someone's only copy. */
private val Context.dataStore: DataStore<Preferences> by preferencesDataStore(name = "fiatlife_prefs")

@Module
@InstallIn(SingletonComponent::class)
object AppModule {

    @Provides
    @Singleton
    fun provideJson(): Json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        prettyPrint = false
        isLenient = true
    }

    @Provides
    @Singleton
    fun provideDataStore(@ApplicationContext context: Context): DataStore<Preferences> {
        return context.dataStore
    }

    @Provides
    @Singleton
    fun providePinPrefs(@ApplicationContext context: Context): PinPrefs {
        return PinPrefs(context)
    }

    @Provides
    @Singleton
    fun provideBillNotificationManager(@ApplicationContext context: Context): BillNotificationManager {
        return BillNotificationManager(context)
    }
}
