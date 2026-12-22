package com.fiatlife.app.di

import android.content.Context
import androidx.room.Room
import com.fiatlife.app.data.server.AttachmentFolder
import com.fiatlife.app.data.server.BankFeed
import com.fiatlife.app.data.server.BankFile
import com.fiatlife.app.data.server.EncryptedAccountShelf
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RoomShelf
import com.fiatlife.app.data.server.SendLaterWorker
import com.fiatlife.app.data.server.ServerDatabase
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.Syncer
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import javax.inject.Singleton

/** FiatLife's own server: the only place this app's data comes from and goes to. */
@Module
@InstallIn(SingletonComponent::class)
object ServerModule {
    @Provides @Singleton
    fun attachments(@ApplicationContext context: Context) = AttachmentFolder(context)

    @Provides @Singleton
    fun store(@ApplicationContext context: Context, attachments: AttachmentFolder): RecordStore {
        val db = Room.databaseBuilder(context, ServerDatabase::class.java, ServerDatabase.NAME).build()
        return RecordStore(RoomShelf(db.ledger()), attachments)
    }

    @Provides @Singleton
    fun session(@ApplicationContext context: Context, store: RecordStore, attachments: AttachmentFolder, bank: BankFile) =
        ServerSession(EncryptedAccountShelf(context), store, forgetFiles = { attachments.clear(); bank.clear() })

    @Provides @Singleton
    fun bankFile(@ApplicationContext context: Context) = BankFile(context)

    @Provides @Singleton
    fun bank(session: ServerSession, file: BankFile) = BankFeed(session, file)

    @Provides @Singleton
    fun view(session: ServerSession, store: RecordStore) = HouseholdView(session, store)

    @Provides @Singleton
    fun syncer(@ApplicationContext context: Context, session: ServerSession, store: RecordStore, bank: BankFeed) =
        Syncer(session, store, CoroutineScope(SupervisorJob() + Dispatchers.Default), bank) { SendLaterWorker.schedule(context) }
}
