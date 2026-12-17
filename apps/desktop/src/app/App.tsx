import { CircleAlert, CircleCheck, FlaskConical, X } from "lucide-react";
import { useAppInfo, useLive } from "../engine/context";
import { CreateRegister } from "../screens/createRegister/CreateRegister";
import { JoinAgainScreen } from "../screens/JoinAgain";
import { JoinRegister } from "../screens/JoinRegister";
import { OpenOwnRegister } from "../screens/OpenOwnRegister";
import { RegisterList } from "../screens/RegisterList";
import { RegisterScreen } from "../screens/RegisterScreen";
import { OwnerAccessScreen } from "../screens/ReplaceOwnerAccess";
import { Skeleton, errorMessage } from "../ui/ui";
import { Notices } from "./Notices";
import { useRoute } from "./route";
import { useTasks } from "./tasks";
import { UpdateBanner, UpdatesProvider, useUpdates } from "./updates";

export function App() {
  return (
    <UpdatesProvider>
      <Shell />
    </UpdatesProvider>
  );
}

function Shell() {
  const route = useRoute();
  const registers = useLive((engine) => engine.listRegisters(), "registers");
  const { trial } = useAppInfo();
  const { banner } = useUpdates();

  let screen;
  if (registers.state === "error") {
    screen = (
      <main className="page narrow">
        <p role="alert">{errorMessage(registers.error)}</p>
      </main>
    );
  } else if (registers.state !== "ready") {
    screen = <Skeleton lines={3} />;
  } else if (route.screen === "create") {
    screen = <CreateRegister />;
  } else if (route.screen === "join") {
    screen = <JoinRegister />;
  } else if (route.screen === "open-own") {
    screen = <OpenOwnRegister />;
  } else if (route.screen === "owner-access") {
    screen = <OwnerAccessScreen key={route.folder} folder={route.folder} />;
  } else if (route.screen === "join-again") {
    screen = <JoinAgainScreen key={route.folder} folder={route.folder} />;
  } else if (route.screen === "registers") {
    screen = <RegisterList entries={registers.data} />;
  } else {
    const open = registers.data.flatMap((entry) =>
      entry.state === "open" ? [entry.register] : [],
    );
    const register = open.find((r) => r.id === route.registerId);
    screen = register ? (
      <RegisterScreen
        key={register.id}
        register={register}
        showAllRegisters={registers.data.length > 1}
        route={route}
      />
    ) : (
      <RegisterList entries={registers.data} />
    );
  }

  return (
    <div
      className={["shell", trial && "has-trial", banner && "has-update"].filter(Boolean).join(" ")}
    >
      {trial && <TrialBanner />}
      <UpdateBanner />
      <div className="app">{screen}</div>
      <Notices />
      <Toasts />
    </div>
  );
}

function TrialBanner() {
  return (
    <div className="trial-banner" role="note">
      <FlaskConical aria-hidden size={16} />
      <span>
        <strong>Trial.</strong> Files are kept in a folder on this computer instead of online.
        Nobody else can reach them.
      </span>
    </div>
  );
}

function Toasts() {
  const tasks = useTasks();
  return (
    <div className="toasts" role="status" aria-live="polite">
      {tasks.toasts.map((toast) => (
        <div key={toast.id} className={`toast toast-${toast.tone}`}>
          {toast.tone === "done" ? (
            <CircleCheck aria-hidden size={18} />
          ) : (
            <CircleAlert aria-hidden size={18} />
          )}
          <span>{toast.message}</span>
          <button
            type="button"
            className="icon-button"
            aria-label="Dismiss"
            onClick={() => {
              tasks.dismiss(toast.id);
            }}
          >
            <X aria-hidden size={16} />
          </button>
        </div>
      ))}
    </div>
  );
}
