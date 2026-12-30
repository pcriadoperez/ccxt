import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    private let screen = Screen()

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = screen
        window.makeKeyAndVisible()
        self.window = window
        return true
    }
    func applicationDidEnterBackground(_ application: UIApplication) { screen.sleep() }
    func applicationWillEnterForeground(_ application: UIApplication) { screen.wake() }
}
