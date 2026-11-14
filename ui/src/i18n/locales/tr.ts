/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: tr.ts
 * Author: Ahmet Kiremitci
 * Description: Placeholder Turkish translation dictionary
 */

import type { Translations } from './en';

/**
 * Second locale that proves the i18n plumbing works end to end. The wording is
 * provisional and will be reviewed by a native speaker before the first release.
 */
export const tr: Translations = {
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
            description: 'Tema, arayüz dili, veri klasörü ve güvenlik tercihlerini düzenleyin.',
        },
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
            'Henüz kayıtlı proje yok. AgentUndo komut satırıyla bir proje kaydedin, ardından yenileyin.',
        noAgents: 'Bu proje için kayıtlı ajan oturumu yok.',
        noSessions: 'Bu proje için kayıtlı oturum yok.',
        loading: 'Yükleniyor…',
        loadingProjects: 'Projeler yükleniyor…',
        errorTitle: 'Bir sorun oluştu',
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
    },
    footer: {
        phase: '1. Aşama · Temel',
        slogan: 'Anlık görüntüler ve geri yükleme bilgisayarınızda kalır.',
    },
};
