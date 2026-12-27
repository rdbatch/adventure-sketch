type Section = { title: string; blocks: (string | string[])[] };

const GOOGLE_POLICY = "https://developers.google.com/terms/api-services-user-data-policy";

const SECTIONS: Section[] = [
  {
    title: "What we collect",
    blocks: [
      "From Google sign-in. When you sign in with Google we get your Google account id, your email address, your name and your profile photo. We ask for no other Google data. We do not read your Gmail, Drive, Calendar or contacts.",
      "What you add. Trips, cities, dates, lists, lodging, travel legs, day plans, notes, your home country and home city, a profile picture if you upload one (it replaces your Google photo and is shown to people on your trips), and the email addresses of travel companions you add.",
      "Usage data. We use Amazon CloudWatch RUM to measure errors and page speed. It records page names (not full links), error messages, load times, the browser family and your country. It sets one first-party cookie, cwr_s, with a random session id. It does not record your name, email, trip content or share links. If your browser sends Do Not Track or Global Privacy Control, we do not start it.",
    ],
  },
  {
    title: "How we use it",
    blocks: [
      [
        "To sign you in and show your trips.",
        "To let people you invite see and edit a trip.",
        "To write destination briefings. The city and country of a stop are sent to an AI model (Amazon Bedrock) and a web search service. Your name, email and notes are not sent.",
        "To fill in a form from a picture when you choose to upload one. The image is sent to an AI model (Amazon Bedrock) and a text reader (Amazon Textract), read in memory for that request and not stored or used to train models.",
        "To find and fix errors.",
      ],
      "We do not sell your data. We do not show ads. We do not use your data to train AI models.",
    ],
  },
  {
    title: "Who can see your data",
    blocks: [
      [
        "People you add to a trip, at the role you give them (editor or viewer).",
        "Anyone with a share link, for the sections you chose to share. Share pages show no emails or user ids. You can delete a share link at any time.",
        "Our hosting provider, Amazon Web Services (region us-east-2, United States), which stores the data for us.",
      ],
      "If you add someone's email as a companion, that person can see that you added them and can opt out.",
    ],
  },
  {
    title: "How long we keep it",
    blocks: ["We keep your data until you delete it. Usage data in CloudWatch is kept for 30 days."],
  },
  {
    title: "Your choices",
    blocks: [
      [
        "Edit or delete trips and items in the app.",
        "Delete your account in the app. This removes your profile, memberships, companions and every trip you own.",
        "Ask us for a copy of your data or for help deleting it.",
        "Remove Adventure Sketch's access in your Google account settings at any time.",
      ],
    ],
  },
  {
    title: "Security",
    blocks: ["Data is stored encrypted at rest and sent over HTTPS. Sign-in uses Amazon Cognito. Share links use long random tokens."],
  },
  {
    title: "Children",
    blocks: ["Adventure Sketch is not for children under 13. We do not knowingly collect their data."],
  },
  {
    title: "Changes",
    blocks: ["If we change this policy we update this page. If the change is large we tell you in the app."],
  },
];

/** Public privacy policy. Plain text only; the one link is a fixed constant. Mirrors docs/PRIVACY.md. */
export function Privacy() {
  return (
    <article className="privacy fade-in">
      <h1>Adventure Sketch Privacy Policy</h1>
      <p>Adventure Sketch is a trip planner. This page says what data it keeps and why.</p>
      {SECTIONS.map((s) => (
        <section key={s.title}>
          <h2>{s.title}</h2>
          {s.blocks.map((b, i) =>
            Array.isArray(b) ? (
              <ul key={i}>{b.map((li) => <li key={li}>{li}</li>)}</ul>
            ) : (
              <p key={i}>{b}</p>
            ),
          )}
        </section>
      ))}
      <section>
        <h2>Google API Services</h2>
        <p>
          Adventure Sketch's use of information received from Google APIs follows the{" "}
          <a href={GOOGLE_POLICY} rel="noopener noreferrer">Google API Services User Data Policy</a>, including the Limited Use requirements.
        </p>
      </section>
    </article>
  );
}
