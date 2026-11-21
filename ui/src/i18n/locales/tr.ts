/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: tr.ts
 * Author: Ahmet Kiremitci
 * Description: Placeholder Turkish translation dictionary
 */

/**
 * Second locale that proves the i18n plumbing works end to end. The wording is
 * provisional and will be reviewed by a native speaker before the first release.
 */
export const tr = {
    app: {
        name: 'AgentUndo',
        slogan: 'Yapay Zeka Kodlama Ajanları için Bağımsız Güvenlik Katmanı',
    },
    nav: {
        label: 'Bölümler',
        dashboard: 'Kontrol Paneli',
        projects: 'Projeler',
        activity: 'Etkinlik Geçmişi',
        recovery: 'Geri Yükleme',
        review: 'YZ İncelemesi',
        improvement: 'Kod İyileştirme',
        standards: 'Standart Uyumu',
        providers: 'YZ Sağlayıcıları',
        settings: 'Ayarlar',
    },
    sections: {
        dashboard: {
            title: 'Kontrol Paneli',
            description:
                'İzlenen projelere, son ajan etkinliğine ve geri yükleme hazırlığına tek yerden bakın.',
        },
        projects: {
            title: 'Projeler',
            description:
                'Yerel depoları kaydedin ve AgentUndo’nun koruduğu proje kayıtlarını gözden geçirin.',
        },
        activity: {
            title: 'Etkinlik Geçmişi',
            description:
                'İzlenen tüm ajan işlemlerini ve değiştirdikleri dosyaları sırayla inceleyin.',
        },
        recovery: {
            title: 'Geri Yükleme',
            description:
                'Anlık görüntü alın, deneme çalıştırmasıyla önizleyin ve uygulamadan önce sonucu doğrulayın.',
        },
        review: {
            title: 'YZ İncelemesi',
            description:
                'Ajan değişikliklerinin otomatik incelemelerini okuyun. YZ kullanımı isteğe bağlıdır ve izninizi gerektirir.',
        },
        improvement: {
            title: 'Kod İyileştirme',
            description:
                'Kapsamı belirli iyileştirme önerilerini inceleyin ve hangilerinin uygulanacağına karar verin.',
        },
        standards: {
            title: 'Standart Uyumu',
            description:
                'Bir projenin AgentUndo geliştirme standartlarına uyup uymadığını kontrol edin.',
        },
        providers: {
            title: 'YZ Sağlayıcıları',
            description:
                'Yerel ve ücretsiz YZ sağlayıcılarını yapılandırın. Açık izin olmadan hiçbir sağlayıcıya bağlanılmaz.',
        },
        settings: {
            title: 'Ayarlar',
            description:
                'Temayı ve arayüz dilini ayarlayın, veri klasörünü inceleyin ve güvenlik korumalarını gözden geçirin.',
        },
            eyebrow: 'Standartlar',
            scan: 'Tara',
            scanning: 'Taranıyor…',
            refresh: 'Yenile',
            refreshing: 'Yenileniyor…',
            browserPreviewNote:
                'Masaüstü arka ucu bağlı değil; standart tarama sonuçları önizleme değerleridir.',
            projectTitle: 'Proje',
            projectHint: 'Taranacak kayıtlı bir proje seçin.',
            summaryTitle: 'Özet',
            scannedFiles: 'İncelenen dosyalar',
            skippedFiles: 'Atlanan dosyalar',
            errors: 'Hatalar',
            warnings: 'Uyarılar',
            truncated: 'Rapor limit tarafından kısaltıldı',
            noFindings: 'Sapma bulunamadı.',
            findingsTitle: 'Bulgular',
            findingsEmpty: 'Tarama seçilen proje için hiç sapma bulmadı.',
            ruleCatalogTitle: 'Kural kataloğu',
            ruleCatalogHint:
                'Aşağıdaki dört kural, AgentUndo ile gelen varsayılan profildir. Eksik bir kural seti üzerindeki bir yüzde, ne denetlendiğini abartır, bu yüzden genel bir uyum puanı gösterilmez.',
            rulesNotChecked:
                'Bu tarama aşağıdaki AgentUndo standartlarını denetlemez: git commit mesajı biçimi (Conventional Commits), dil kuralları, otomatik üretilen dosyalardaki dosya başlıkları ve sahiplik/geçiş kuralları.',
            scanErrorTitle: 'Standart tarama okunamadı',
            retry: 'Yeniden dene',
        },
    settings: {
        eyebrow: 'Tercihler',
        refresh: 'Yenile',
        refreshing: 'Yenileniyor…',
        browserPreviewNote:
            'Masaüstü arka ucu bağlı değil; sürüm ve veri klasörü bilgileri önizleme değerleridir.',
        themeTitle: 'Renk teması',
        themeLegend: 'Bir tema seçin',
        themeHint:
            'Hem burada hem üst çubuktaki anahtarda hemen uygulanır ve bu makinede saklanır.',
        languageTitle: 'Arayüz dili',
        languageLegend: 'Bir dil seçin',
        languageHint:
            'Hem burada hem üst çubuktaki seçicide hemen uygulanır ve bu makinede saklanır.',
        appInfoTitle: 'Uygulama bilgileri',
        appInfoLoading: 'Uygulama bilgileri yükleniyor…',
        appInfoErrorTitle: 'Uygulama bilgileri okunamadı',
        productName: 'Ürün',
        version: 'Sürüm',
        tauriVersion: 'Tauri çalışma zamanı',
        tauriUnavailable: 'Bildirilmedi',
        dataTitle: 'Veri klasörü',
        dataHint:
            'AgentUndo veritabanını ve anlık görüntülerini burada tutar. Bu ekran yalnızca konumu bildirir; hiçbir şey oluşturmaz veya değiştirmez.',
        dataLoading: 'Veri klasörü çözümleniyor…',
        dataErrorTitle: 'Veri klasörü okunamadı',
        dataPath: 'Yol',
        dataState: 'Durum',
        dataPresent: 'Mevcut',
        dataMissing: 'Yok',
        dataMissingHint:
            'Klasör diskte yok. AgentUndo onu ilk kez veri yazdığında oluşturur; bu ekranı açmak hiçbir şey oluşturmaz.',
        retry: 'Yeniden dene',
        policyTitle: 'Güvenlik korumaları',
        policyIntro:
            'Her uygulama aynı denetimlerden geçer. AgentUndo içindeki hiçbir ekran veya tercih bu korumaları kapatamaz.',
        policyConfirm:
            'Açık onay: bir plan ancak incelediğinizi onayladıktan sonra uygulanır.',
        policyFingerprint:
            'Parmak izi denetimi: uygulama, önizlediğiniz planın parmak izine bağlıdır ve plan bu arada değiştiyse reddedilir.',
        policyResolutions:
            'Dosya bazında çakışmalar: her çakışan dosya ayrı ayrı, mevcut içeriği koru, yine de geri yükle veya iptal et olarak çözülür.',
        policyFooter:
            'Bu korumaları bu ekran değil, arka uç uygular. Hiçbir ayar, anahtar veya tercih bunları zayıflatmaz.',
    },
    standards: {
        eyebrow: 'Standartlar',
        scan: 'Tara',
        scanning: 'Taranıyor…',
        refresh: 'Yenile',
        refreshing: 'Yenileniyor…',
        browserPreviewNote:
            'Masaüstü arka ucu bağlı değil; standart tarama sonuçları önizleme değerleridir.',
        projectTitle: 'Proje',
        projectHint: 'Taranacak kayıtlı bir proje seçin.',
        summaryTitle: 'Özet',
        scannedFiles: 'İncelenen dosyalar',
        skippedFiles: 'Atlanan dosyalar',
        errors: 'Hatalar',
        warnings: 'Uyarılar',
        truncated: 'Rapor limit tarafından kısaltıldı',
        noFindings: 'Sapma bulunamadı.',
        findingsTitle: 'Bulgular',
        findingsEmpty: 'Tarama seçilen proje için hiç sapma bulmadı.',
        ruleCatalogTitle: 'Kural kataloğu',
        ruleCatalogHint:
            'Aşağıdaki dört kural, AgentUndo ile gelen varsayılan profildir. Eksik bir kural seti üzerindeki bir yüzde, ne denetlendiğini abartır, bu yüzden genel bir uyum puanı gösterilmez.',
        rulesNotChecked:
            'Bu tarama aşağıdaki AgentUndo standartlarını denetlemez: git commit mesajı biçimi (Conventional Commits), dil kuralları, otomatik üretilen dosyalardaki dosya başlıkları ve sahiplik/geçiş kuralları.',
        scanErrorTitle: 'Standart tarama okunamadı',
        retry: 'Yeniden dene',
    },
    dashboard: {
        eyebrow: 'Genel Bakış',
        refresh: 'Yenile',
        refreshing: 'Yenileniyor…',
        browserPreviewNote:
            'Masaüstü arka ucu bağlı değil; kontrol paneli kayıtlı veriler yerine boş bir önizleme okuyor.',
        projectsTitle: 'Projeler',
        projectsRegistered: 'kayıtlı',
        projectsListLabel: 'Kayıtlı projeler',
        projectsLoading: 'Projeler yükleniyor…',
        projectsErrorTitle: 'Projeler okunamadı',
        projectsEmpty: 'Henüz kayıtlı proje yok.',
        projectsEmptyHint:
            'Korumaya başlamak için bir proje kaydedin. Etkinliği ve geri yükleme hazırlığı ardından bu panelde görünür.',
        openProjects: 'Projeleri aç',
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
        openRecovery: 'Geri Yüklemeyi aç',
        recoveryReadOnlyHint:
            'Bu ekran yalnızca okur. Planlama, uygulama ve çökme kurtarma Geri Yükleme ekranında kalır.',
        retry: 'Yeniden dene',
    },
    projects: {
        eyebrow: 'Projeler',
        errorTitle: 'Bir sorun oluştu',
        dismissError: 'Kapat',
        registerTitle: 'Proje kaydet',
        registerHint:
            'Mutlak bir klasör yolu ekleyin. AgentUndo ajanların bu klasörde yaptığı değişiklikleri korur; kayıt işlemi klasörün kendisini hiçbir zaman değiştirmez.',
        rootLabel: 'Proje klasörü',
        rootPlaceholder: '/Users/siz/Projeler/uygulama',
        nameLabel: 'Görünen ad (isteğe bağlı)',
        namePlaceholder: 'Boş bırakılırsa klasör adından türetilir',
        rootRequired: 'Proje klasörünün mutlak yolunu girin.',
        rootNotAbsolute:
            'Proje klasörü mutlak bir yol olmalıdır, örneğin /Users/siz/Projeler/uygulama.',
        register: 'Projeyi kaydet',
        registering: 'Kaydediliyor…',
        refresh: 'Yenile',
        listTitle: 'Kayıtlı projeler',
        listCount: 'kayıtlı',
        loading: 'Projeler yükleniyor…',
        loadFailedHint:
            'Proje kaydı okunamadı, bu nedenle hiçbir proje gösterilmiyor.',
        emptyTitle: 'Henüz kayıtlı proje yok.',
        emptyHint:
            'Korumaya başlamak için yukarıdan bir klasör kaydedin. Kayıt sırasında klasörün içine hiçbir şey yazılmaz.',
        noProjects:
            'Henüz kayıtlı proje yok. Projeler ekranında bir proje kaydedin, sonra yenileyin.',
        registeredAt: 'Kayıt',
        remove: 'Kayıttan kaldır',
        removeDialogTitle: 'Bu proje kayıttan kaldırılsın mı?',
        removeDialogLead:
            'Yalnızca AgentUndo kayıt girdisi kaldırılır. Proje klasörü ve içindeki tüm dosyalar olduğu gibi kalır — hiçbir şey silinmez, taşınmaz veya değiştirilmez.',
        removeDialogDetail:
            'Kaydedilmiş geçmiş (oturumlar, değişiklik kümeleri ve geri yükleme işlemleri) korunur. Aynı klasörü yeniden eklediğinizde proje, geçmişiyle birlikte geri gelir.',
        removeConfirm: 'Kayıttan kaldır',
        removeCancel: 'Projeyi koru',
        removing: 'Kaldırılıyor…',
        noticeRegistered: 'Proje kaydedildi.',
        noticeRestored: 'Proje, mevcut numarası ve geçmişiyle geri yüklendi.',
        noticeRemoved:
            'Proje kayıttan kaldırıldı. Klasörü, dosyaları ve geçmişi olduğu gibi duruyor.',
        noticeAlreadyRemoved:
            'Bu proje zaten kayıttan kaldırılmıştı; hiçbir şey değiştirilmedi.',
        browserPreviewNote:
            'Masaüstü arka ucu bağlı değil; proje kaydı tarayıcı önizlemesinde okunamaz veya değiştirilemez.',
        selectedBadge: 'Seçili',
        detailTitle: 'Proje ayrıntıları',
        detailHint:
            'Kayıt bilgisini ve geri yükleme hazırlığını incelemek için listeden bir proje seçin.',
        detailRegistryTitle: 'Kayıt bilgisi',
        detailName: 'Ad',
        detailRoot: 'Kök klasör',
        detailUpdatedAt: 'Güncellendi',
        detailRecoveryTitle: 'Geri yükleme hazırlığı',
        detailLatest: 'Son işlem',
        detailEmpty: 'Bu proje için henüz geri yükleme işlemi kaydedilmedi.',
        detailHistoryTitle: 'Son geri yükleme işlemleri',
        detailLoading: 'Geri yükleme hazırlığı yükleniyor…',
        detailErrorTitle: 'Geri yükleme hazırlığı okunamadı',
        detailRetry: 'Yeniden dene',
        detailLockWarning:
            'Bu proje kilidini başka bir geri yükleme çalışması tutuyor. Çalışma bitene kadar aşağıdaki sayılar ve geçmiş değişebilir.',
    },
    activity: {
        eyebrow: 'Etkinlik',
        errorTitle: 'Bir sorun oluştu',
        dismissError: 'Kapat',
        browserPreviewNote:
            'Masaüstü arka ucu bağlı değil; etkinlik geçmişi tarayıcı önizlemesinden okunamaz.',
        filtersTitle: 'Filtreler',
        filtersHint:
            'Geçmişi proje, ajan veya dosya yolunun bir parçasına göre daraltın. Filtreler birlikte uygulanır ve liste her zaman en yeni işlemle başlar.',
        projectLabel: 'Proje',
        allProjects: 'Tüm projeler',
        agentLabel: 'Ajan',
        allAgents: 'Tüm ajanlar',
        fileLabel: 'Dosya',
        filePlaceholder: 'Proje-göreli yolun bir parçası, ör. src/lib',
        filtersActive: 'Aktif filtreler',
        resetFilters: 'Filtreleri sıfırla',
        listTitle: 'Kayıtlı işlemler',
        loading: 'Etkinlik yükleniyor…',
        loadFailedHint: 'Etkinlik geçmişi okunamadı; hiçbir işlem gösterilmiyor.',
        emptyTitle: 'Henüz kayıtlı ajan işlemi yok.',
        emptyHint:
            'Bir ajan, kayıtlı bir projede dosya değiştirdiğinde işlemleri burada görünür.',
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
        openInRecoveryHint:
            'Geri Yükleme, bu proje ve oturum seçili olarak açılır. Hiçbir şey geri yüklenmeden önce planı orada inceleyin; bu ekran asla yazmaz.',
    },
    recovery: {
        eyebrow: 'Geri Yükleme',
        controlsTitle: 'Geri yükleme planla',
        controlsHint:
            'Kaydedilmiş değişiklik kümelerine karşı seçmeli bir geri alma veya yeniden uygulama planlayın, ardından açıkça onaylayarak uygulayın.',
        projectLabel: 'Proje',
        projectPlaceholder: 'Bir proje seçin',
        scopeLabel: 'Kapsam',
        scopeProject: 'Proje (en son değişiklik kümesi)',
        scopeAgent: 'Ajan',
        scopeSession: 'Oturum',
        scopeFile: 'Dosya',
        scopeOperation: 'İşlem',
        agentPlaceholder: 'Bir ajan seçin',
        sessionPlaceholder: 'Bir oturum seçin',
        filePlaceholder: 'src/yol/dosya.rs',
        operationPlaceholder: 'İşlem numarası, ör. 42',
        directionLabel: 'Yön',
        directionUndo: 'Geri al',
        directionRedo: 'Yeniden uygula',
        preview: 'Önizle',
        previewing: 'Planlanıyor…',
        apply: 'Planı uygula',
        applying: 'Uygulanıyor…',
        refresh: 'Yenile',
        reload: 'Yeniden yükle',
        noProjects:
            'Henüz kayıtlı proje yok. Projeler ekranından bir proje kaydedin, ardından yenileyin.',
        noAgents: 'Bu proje için kayıtlı ajan oturumu yok.',
        noSessions: 'Bu proje için kayıtlı oturum yok.',
        loading: 'Yükleniyor…',
        loadingProjects: 'Projeler yükleniyor…',
        errorTitle: 'Bir sorun oluştu',
        projectsErrorTitle: 'Proje listesi okunamadı',
        projectErrorTitle: 'Projenin geri yükleme verisi okunamadı',
        dismissError: 'Kapat',
        statusTitle: 'Günlük durumu',
        statusPlanned: 'Planlandı',
        statusApplying: 'Uygulanıyor',
        statusApplied: 'Uygulandı',
        statusFailed: 'Başarısız',
        statusRolledBack: 'Geri alındı',
        statusTotal: 'Toplam',
        lockHeld: 'Proje kilitli',
        lockFree: 'Proje kilidi açık',
        lockHolder: 'Kilit sahibi',
        lockHeldFor: 'kilitli süre',
        lockHolderUnknown: 'Proje kilidi var ancak kilidi tutan süreç belirlenemiyor.',
        lockStale: 'Proje kilidi bayat; sonraki kurtarma çalışması kilidi devralacak.',
        lockStaleOwnerDead:
            'Proje kilidini tutan süreç artık yok; sonraki kurtarma çalışması kilidi devralacak.',
        planTitle: 'Plan önizlemesi',
        planSummary: 'Özet',
        planFingerprint: 'Parmak izi',
        planChangeSets: 'Değişiklik kümeleri',
        planActionable: 'İşlem yapılacak dosyalar',
        planIdempotent: 'Zaten hedefte',
        planEmpty: 'Bu plan için kapsamda dosya yok.',
        planEmptyHint:
            'Başka bir kapsam seçin veya bir ajan değişiklik kümesi kaydedin, ardından yeniden önizleyin.',
        filesTitle: 'Dosyalar',
        selectedFile: 'Seçili dosya',
        selectFileHint: 'Fark önizlemesini okumak için bir dosya seçin.',
        fileIdempotent: 'Zaten hedefte',
        fileConflict: 'Çakışma',
        fileClean: 'Temiz',
        fileNoPreview: 'Bu dosya için fark önizlemesi yok.',
        modeLabel: 'İzinler',
        modeHint:
            'Geri yüklenen dosyaya yazılacak izin bitleri. Setuid, setgid ve sticky bitleri geri yüklenmez.',
        modeLegacy: 'eski kayıt',
        modeLegacyHint:
            'Bu değişiklik için izin bitleri kaydedilmedi: var olan dosya mevcut izinlerini korur, olmayan dosya ise 0600 özel varsayılanıyla (klasörlerde 0700) oluşturulur.',
        diffTitle: 'Fark önizlemesi',
        actionRestore: 'Geri yükle',
        actionDelete: 'Sil',
        actionKeepCurrent: 'Mevcut içeriği koru',
        actionRestoreAnyway: 'Yine de geri yükle',
        conflictsTitle: 'Çakışma çözümü',
        conflictsHint:
            'Mevcut içeriği korumak çakışan dosyayı atlar. Yine de geri yükleme, güvenlik anlık görüntüsü alındıktan sonra dosyanın üzerine yazar.',
        conflictsGlobalHint:
            'Her çakışan dosya ayrı ayrı çözümlenir; güvenlik anlık görüntüsü yalnızca yine de geri yüklemeyi seçtiğiniz dosyalar için alınır.',
        conflictKeepCurrent: 'Mevcut içeriği koru (atla)',
        conflictRestoreAnyway: 'Kaydedilmiş içeriği yine de geri yükle',
        conflictAbort: 'İşlemi iptal et',
        safetyAck:
            'Mevcut içeriğin üzerine yazılmadan önce bir güvenlik anlık görüntüsü alınacağını anlıyorum.',
        confirmApply: 'Bu planı inceledim ve uygulamak istiyorum.',
        applyDisabledHint: 'Uygulamadan önce bir plan önizleyin ve onaylayın.',
        abortSelectedHint:
            'Bir çakışma iptal olarak ayarlandı. Mevcut içeriği koru veya yine de geri yükle seçin, ardından yeniden önizleyin.',
        stalePlanTitle: 'İncelenen plan güncel değil',
        stalePlanMessage:
            'Plan incelendikten sonra değişti, bu nedenle hiçbir şey uygulanmadı. Planı yeniden önizleyin ve uygulamadan önce yeni sonucu inceleyin.',
        outcomeTitle: 'Uygulama sonucu',
        outcomeResult: 'Sonuç',
        outcomeOperation: 'İşlem',
        outcomeMessage: 'Mesaj',
        outcomeNoOperation: 'Günlük işlemi oluşturulmadı.',
        outcomeNoFiles: 'Hiçbir dosya değiştirilmedi veya atlanmadı.',
        outcomeSkippedHint:
            'Dosya zaten hedef durumundaydı veya seçtiğiniz çözüm onu atladı.',
        outcomeApplied: 'Uygulandı',
        outcomeSkipped: 'Atlandı',
        outcomeConflict: 'Çakışma',
        outcomeRolledBack: 'Geri alındı',
        outcomeFailed: 'Başarısız',
        safetySnapshotsTitle: 'Güvenlik anlık görüntüleri',
        safetySnapshotsNone: 'Güvenlik anlık görüntüsü gerekmedi.',
        historyTitle: 'Geri yükleme geçmişi',
        historyEmpty: 'Bu proje için henüz geri yükleme işlemi kaydedilmedi.',
        historyLoadFailed: 'Geri yükleme geçmişi okunamadı; hiçbir işlem gösterilmiyor.',
        historyId: 'No',
        historyKind: 'Tür',
        historyStatus: 'Durum',
        historyFiles: 'Dosya',
        historyCreated: 'Oluşturulma',
        historyFinished: 'Bitiş',
        historyError: 'Hata',
        kindUndo: 'Geri al',
        kindRedo: 'Yeniden uygula',
        crashTitle: 'Çökme kurtarma',
        crashHint:
            'Uygulama sırasında kesintiye uğramış günlük işlemlerini uzlaştırır. Bu kontrol hiçbir dosya yazmaz.',
        crashRecover: 'Çökme kurtarmayı çalıştır',
        crashRecovering: 'Uzlaştırılıyor…',
        crashEmpty: 'Kesintiye uğramış işlem bulunamadı.',
        crashRecovered: 'işlem uzlaştırıldı',
        scopeResolved: 'Çözümlenen kapsam',
        handOverDropped:
            'Başka bir ekrandan devredilen proje burada kayıtlı değil; devir temizlendi. Bir proje ve kapsam seçip planı önizleyin.',
        browserPreviewNote:
            'Masaüstü arka ucu bağlı değil; ekran önizleme verisiyle çalışıyor.',
    },
    common: {
        placeholderTitle: 'Sonraki bir aşamada geliyor',
        placeholderNote:
            'Bu ekran 1. aşama gezinme iskeletinin bir parçasıdır. İşlevselliği sonraki bir aşamada eklenecektir.',
        routeLabel: 'Yol',
        statusLabel: 'Durum',
        statusScaffolded: 'İskelet',
        language: 'Dil',
        theme: 'Tema',
        themeLight: 'Açık',
        themeDark: 'Koyu',
        themeToggleLabel: 'Renk temasını değiştir',
        mainNavigationLabel: 'Ana gezinme',
        line: 'satır {line}',
    },
    footer: {
        phase: '1. Aşama · Temel',
        slogan: 'Anlık görüntüler ve geri yükleme bilgisayarınızda kalır.',
    },
};

