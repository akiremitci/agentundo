/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: activity.ts
 * Author: Ahmet Kiremitci
 * Description: Turkish strings for the activity history screen
 */

export const activity = {
    liveActivityRecorded: 'Bir araç adaptörü yeni etkinlik kaydetti.',
    liveActivityRefresh: 'Listeyi yenile',
    liveActivityDismiss: 'Kapat',
    eyebrow: 'Etkinlik',
    errorTitle: 'Bir sorun oluştu',
    dismissError: 'Kapat',
    browserPreviewNote:
        'Masaüstü arka ucu bağlı değil; etkinlik geçmişi tarayıcı önizlemesinden okunamaz.',
    filtersTitle: 'Filtreler',
    filtersHint:
        'Geçmişi proje, ajan, sağlayıcı, model, görev referansı veya dosya yolunun bir parçasına göre daraltın. Filtreler birlikte uygulanır ve liste her zaman en yeni işlemle başlar.',
    filters: {
        provider: 'Sağlayıcı',
        model: 'Model',
        taskRef: 'Görev referansı',
    },
    columns: {
        provider: 'Sağlayıcı',
        model: 'Model',
        taskRef: 'Görev',
    },
    projectLabel: 'Proje',
    allProjects: 'Tüm projeler',
    agentLabel: 'Ajan',
    allAgents: 'Tüm ajanlar',
    fileLabel: 'Dosya',
    filePlaceholder: 'Proje-göreli yolun bir parçası, ör. src/lib',
    providerPlaceholder: 'ör. openai',
    modelPlaceholder: 'ör. gpt-5',
    taskPlaceholder: 'ör. AG-42',
    filtersActive: 'Aktif filtreler',
    resetFilters: 'Filtreleri sıfırla',
    listTitle: 'Kayıtlı işlemler',
    loading: 'Etkinlik yükleniyor…',
    loadFailedHint: 'Etkinlik geçmişi okunamadı; hiçbir işlem gösterilmiyor.',
    emptyTitle: 'Henüz kayıtlı ajan işlemi yok.',
    emptyHint: 'Bir ajan, kayıtlı bir projede dosya değiştirdiğinde işlemleri burada görünür.',
    emptyFilteredHint:
        'Geçerli filtrelerle eşleşen kayıtlı işlem yok. Tüm geçmişi görmek için filtreleri sıfırlayın.',
    showing: 'Gösterilen',
    of: '/',
    loadMore: 'Daha fazla yükle',
    loadingMore: 'Daha fazla yükleniyor…',
    noFiles: 'Dosya yok',
    noAgent: 'Ajan kaydedilmemiş',
    sessionId: 'Oturum',
    operationId: 'İşlem',
    kindCreated: 'oluşturuldu',
    kindModified: 'değiştirildi',
    kindDeleted: 'silindi',
    detailTitle: 'İşlem ayrıntısı',
    detailHint: 'Değiştirdiği dosyaları incelemek için bir işlem seçin.',
    detailLoading: 'İşlem yükleniyor…',
    detailRetry: 'Yeniden dene',
    detailProject: 'Proje',
    detailSession: 'Oturum',
    detailOperation: 'İşlem',
    detailChangeSet: 'Değişiklik kümesi',
    detailCreatedAt: 'Kaydedilme',
    changedFiles: 'Değişen dosyalar',
    changedFilesEmpty: 'Bu değişiklik kümesinde dosya değişikliği kaydedilmedi.',
    before: 'Önce',
    after: 'Sonra',
    absent: 'yok',
    legacyMode: 'eski izinler',
    openInRecovery: 'Geri Yükleme ekranında aç',
    openInReview: 'Bu değişiklik kümesini incele',
    openInRecoveryHint:
        'Geri Yükleme, bu proje ve oturum seçili olarak açılır. Hiçbir şey geri yüklenmeden önce planı orada inceleyin; bu ekran asla yazmaz.',
};
