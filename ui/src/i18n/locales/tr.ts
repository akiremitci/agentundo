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
