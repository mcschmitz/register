import { CircleAlert, CircleCheck, X } from "lucide-react";
import { useLive } from "../engine/context";
import { CreateRegister } from "../screens/CreateRegister";
import { JoinRegister } from "../screens/JoinRegister";
import { RegisterList } from "../screens/RegisterList";
import { RegisterScreen } from "../screens/RegisterScreen";
import { Skeleton } from "../ui/ui";
import { useRoute } from "./route";
import { useTasks } from "./tasks";

export function App() {
  const route = useRoute();
  const registers = useLive((engine) => engine.listRegisters(), "registers");

  let screen;
  if (registers.state !== "ready") {
    screen = <Skeleton lines={3} />;
  } else if (route.screen === "create") {
    screen = <CreateRegister />;
  } else if (route.screen === "join") {
    screen = <JoinRegister />;
  } else if (route.screen === "register" || route.screen === "trash") {
    const register = registers.data.find((r) => r.id === route.registerId);
    screen = register ? (
      <RegisterScreen
        key={register.id}
        register={register}
        registers={registers.data}
        route={route}
      />
    ) : (
      <RegisterList registers={registers.data} />
    );
  } else {
    screen = <RegisterList registers={registers.data} />;
  }

  return (
    <>
      <div className="app">{screen}</div>
      <Toasts />
    </>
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
