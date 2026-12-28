import Foundation

/// Only the sender panel opts into an override. Never write AppleLanguages
/// or rebuild the connection controller to change presentation.
enum SenderLanguage: String {
    case system, english = "en", chinese = "zh-Hans"

    func label(_ key: String, in bundle: Bundle = .main) -> String {
        let localized: Bundle
        switch self {
        case .system:
            localized = bundle
        case .english:
            return key
        case .chinese:
            guard let url = bundle.url(forResource: rawValue, withExtension: "lproj"),
                  let selected = Bundle(url: url) else { return key }
            localized = selected
        }
        return localized.localizedString(forKey: key, value: key, table: "SenderPanel")
    }
}
