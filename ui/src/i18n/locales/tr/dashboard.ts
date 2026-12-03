/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: dashboard.ts
 * Author: Ahmet Kiremitci
 * Description: Turkish strings for the dashboard screen
 */

export const dashboard = {
    eyebrow: 'Genel Bakış',
    refresh: 'Yenile',
    refreshing: 'Yenileniyor…',
    browserPreviewNote:
        'Masaüstü arka ucu bağlı değil; kontrol paneli kayıtlı veriler yerine boş bir önizleme okuyor.',

    /* Hero metrik satırı. */
    metricsLabel: 'Çalışma alanı metrikleri',
    metricsProjects: 'Kayıtlı projeler',
    metricsOperations: 'Kayıtlı işlemler',
    metricsJournal: 'Geri yükleme günlüğü',
    metricsNone: 'Henüz yok',
    metricsNoProject: 'Proje bağlamı yok',
    metricsUnavailable: 'Okunamadı',
    metricsApplied: '{count} uygulandı',

    /* Kayıtlı etkinlik penceresinin grafikleri. */
    trendTitle: 'Zaman içinde kayıtlı etkinlik',
    trendHint:
        'En yeni kayıtlı değişiklik kümelerinden dönem başına işlem ve değişen dosya sayısı.',
    trendScope: 'En yeni {loaded} / {total} kayıtlı işlemden oluşturuldu.',
    chartUnavailable: 'Etkinlik okunamadı; bu grafik için çizilecek veri yok.',
    seriesOperations: 'İşlemler',
    seriesFiles: 'Değişen dosyalar',
    compositionTitle: 'Dosya değişikliği dağılımı',
    compositionHint: 'Yüklenen değişiklik kümelerinde oluşturulan, değiştirilen ve silinen dosyalar.',
    fileCreated: 'Oluşturulan',
    fileModified: 'Değiştirilen',
    fileDeleted: 'Silinen',

    /* Projeler paneli. */
    projectsTitle: 'Projeler',
    projectsRegistered: 'kayıtlı',
    projectsListLabel: 'Kayıtlı projeler',
    projectsLoading: 'Projeler yükleniyor…',
    projectsErrorTitle: 'Projeler okunamadı',
    projectsEmpty: 'Henüz kayıtlı proje yok.',
    projectsEmptyHint:
        'Korumaya başlamak için bir proje kaydedin. Etkinliği ve geri yükleme hazırlığı ardından bu panelde görünür.',
    openProjects: 'Projeleri aç',

    /* Son etkinlik paneli. */
    activityTitle: 'Son etkinlik',
    operationsRecorded: 'kayıtlı işlem',
    activityLoading: 'Etkinlik yükleniyor…',
    activityErrorTitle: 'Etkinlik okunamadı',
    agentsRecorded: 'Kayıtlı ajan',
    latestRecord: 'Son işlem',
    noRecords: 'Kayıt yok',
    activityEmpty: 'Henüz kayıtlı ajan işlemi yok.',
    activityEmptyHint:
        'Bir ajan, kayıtlı bir projede dosya değiştirdiğinde işlemleri burada görünür.',
    latestOperations: 'Son işlemler',
    openActivity: 'Etkinlik Geçmişini aç',
    showingNewest: 'En yeni',
    ofTotal: '/',

    /* Geri yükleme hazırlığı paneli. */
    recoveryTitle: 'Geri yükleme hazırlığı',
    recoveryLoading: 'Geri yükleme hazırlığı yükleniyor…',
    recoveryNoProject: 'Geri yükleme hazırlığını okumak için bir proje kaydedin.',
    recoveryProjectLabel: 'Proje bağlamı',
    recoveryErrorTitle: 'Geri yükleme hazırlığı okunamadı',
    recoveryErrorHint: 'Bu projenin geri yükleme günlüğü okunamadı.',
    recoveryRoot: 'Kök klasör',
    recoverySessions: 'Kayıtlı oturum',
    recoveryChangeSet: 'En yeni değişiklik kümesi',
    recoveryEmpty: 'Bu proje için henüz geri yükleme işlemi kaydedilmedi.',
    latestRecovery: 'Son geri yükleme işlemleri',
    journalTitle: 'Günlük durumları',
    journalSeries: 'İşlemler',
    openRecovery: 'Geri Yüklemeyi aç',
    recoveryReadOnlyHint:
        'Bu ekran yalnızca okur. Planlama, uygulama ve çökme kurtarma Geri Yükleme ekranında kalır.',
    retry: 'Yeniden dene',
};
