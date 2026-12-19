package com.fiatlife.app.di

import android.content.Context
import androidx.room.Room
import androidx.room.migration.Migration
import androidx.sqlite.db.SupportSQLiteDatabase
import com.fiatlife.app.data.local.FiatLifeDatabase
import com.fiatlife.app.data.local.dao.BankAccountDao
import com.fiatlife.app.data.local.dao.BillDao
import com.fiatlife.app.data.local.dao.BillerDao
import com.fiatlife.app.data.local.dao.BitcoinWalletDao
import com.fiatlife.app.data.local.dao.BudgetDao
import com.fiatlife.app.data.local.dao.CreditAccountDao
import com.fiatlife.app.data.local.dao.CypherLogSubscriptionDao
import com.fiatlife.app.data.local.dao.GoalDao
import com.fiatlife.app.data.local.dao.PhysicalCashDao
import com.fiatlife.app.data.local.dao.SalaryDao
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import javax.inject.Singleton

private val MIGRATION_1_2 = object : Migration(1, 2) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE IF NOT EXISTS cypherlog_subscriptions (
                dTag TEXT NOT NULL PRIMARY KEY,
                eventId TEXT NOT NULL DEFAULT '',
                tagsJson TEXT NOT NULL DEFAULT '[]',
                createdAt INTEGER NOT NULL DEFAULT 0
            )
        """.trimIndent())
    }
}

private val MIGRATION_2_3 = object : Migration(2, 3) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE IF NOT EXISTS credit_accounts (
                id TEXT NOT NULL PRIMARY KEY,
                jsonData TEXT NOT NULL,
                type TEXT NOT NULL,
                updatedAt INTEGER NOT NULL DEFAULT 0
            )
        """.trimIndent())
    }
}

private val MIGRATION_3_4 = object : Migration(3, 4) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("ALTER TABLE cypherlog_subscriptions ADD COLUMN contentDecryptedJson TEXT")
    }
}

private val MIGRATION_4_5 = object : Migration(4, 5) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE IF NOT EXISTS bank_accounts (
                id TEXT NOT NULL PRIMARY KEY,
                name TEXT NOT NULL
            )
        """.trimIndent())
    }
}

private val MIGRATION_5_6 = object : Migration(5, 6) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE IF NOT EXISTS billers (
                id TEXT NOT NULL PRIMARY KEY,
                name TEXT NOT NULL,
                normalizedName TEXT NOT NULL,
                linkedBillId TEXT,
                updatedAt INTEGER NOT NULL DEFAULT 0
            )
        """.trimIndent())
        db.execSQL("ALTER TABLE bills ADD COLUMN linkedBillerId TEXT")
    }
}

private val MIGRATION_6_7 = object : Migration(6, 7) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("ALTER TABLE billers ADD COLUMN isArchived INTEGER NOT NULL DEFAULT 0")
    }
}

private val MIGRATION_7_8 = object : Migration(7, 8) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE IF NOT EXISTS budget_configs (
                id TEXT NOT NULL PRIMARY KEY,
                jsonData TEXT NOT NULL,
                updatedAt INTEGER NOT NULL DEFAULT 0
            )
        """.trimIndent())
    }
}

private val MIGRATION_8_9 = object : Migration(8, 9) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("ALTER TABLE bank_accounts ADD COLUMN jsonData TEXT NOT NULL DEFAULT ''")
    }
}

private val MIGRATION_9_10 = object : Migration(9, 10) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "CREATE TABLE IF NOT EXISTS bitcoin_wallets " +
                "(id TEXT NOT NULL, name TEXT NOT NULL, jsonData TEXT NOT NULL, PRIMARY KEY(id))"
        )
    }
}

private val MIGRATION_10_11 = object : Migration(10, 11) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "CREATE TABLE IF NOT EXISTS physical_cash " +
                "(id TEXT NOT NULL, name TEXT NOT NULL, jsonData TEXT NOT NULL, PRIMARY KEY(id))"
        )
    }
}

@Module
@InstallIn(SingletonComponent::class)
object DatabaseModule {

    @Provides
    @Singleton
    fun provideDatabase(@ApplicationContext context: Context): FiatLifeDatabase {
        return Room.databaseBuilder(
            context,
            FiatLifeDatabase::class.java,
            FiatLifeDatabase.DATABASE_NAME
        ).addMigrations(
            MIGRATION_1_2,
            MIGRATION_2_3,
            MIGRATION_3_4,
            MIGRATION_4_5,
            MIGRATION_5_6,
            MIGRATION_6_7,
            MIGRATION_7_8,
            MIGRATION_8_9,
            MIGRATION_9_10,
            MIGRATION_10_11
        ).build()
    }

    @Provides
    fun provideSalaryDao(database: FiatLifeDatabase): SalaryDao = database.salaryDao()

    @Provides
    fun provideBillDao(database: FiatLifeDatabase): BillDao = database.billDao()

    @Provides
    fun provideGoalDao(database: FiatLifeDatabase): GoalDao = database.goalDao()

    @Provides
    fun provideCypherLogSubscriptionDao(database: FiatLifeDatabase): CypherLogSubscriptionDao =
        database.cypherLogSubscriptionDao()

    @Provides
    fun provideCreditAccountDao(database: FiatLifeDatabase): CreditAccountDao =
        database.creditAccountDao()

    @Provides
    fun provideBankAccountDao(database: FiatLifeDatabase): BankAccountDao =
        database.bankAccountDao()

    @Provides
    fun provideBillerDao(database: FiatLifeDatabase): BillerDao =
        database.billerDao()

    @Provides
    fun provideBudgetDao(database: FiatLifeDatabase): BudgetDao =
        database.budgetDao()

    @Provides
    fun provideBitcoinWalletDao(database: FiatLifeDatabase): BitcoinWalletDao =
        database.bitcoinWalletDao()

    @Provides
    fun providePhysicalCashDao(database: FiatLifeDatabase): PhysicalCashDao =
        database.physicalCashDao()
}
